//! Installs Orca's Linux `AppImage`, extracted, into `<PORTOBELLO_HOME>/orca`:
//!
//! ```text
//! <PORTOBELLO_HOME>/orca/current -> versions/<version>-<id>   (the install new commands use)
//! <PORTOBELLO_HOME>/orca/versions/<version>-<id>/AppRun       (the Electron app)
//! <PORTOBELLO_HOME>/orca/versions/<version>-<id>/resources/bin/orca-ide (Orca's CLI)
//! ```
//!
//! Every install goes into a fresh directory and `current` is swapped to it atomically,
//! so a failed install leaves the working one alone, and a server that is already
//! running keeps its own files until it is restarted. Old installs are removed by a
//! later install or update once no process runs from them.

use std::collections::HashSet;
use std::fs;
use std::fs::File;
use std::fs::TryLockError;
use std::io;
use std::io::IsTerminal;
use std::io::Read;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context;
use base64::Engine;
use sha2::Digest;
use sha2::Sha512;
use tempfile::TempPath;

use crate::platform::http;

/// Where Orca publishes its releases.
const RELEASES_URL: &str = "https://github.com/stablyai/orca/releases";

/// Written into each install, recording its Orca version as "orca <version>".
const STAMP_FILE: &str = ".portobello-release";

pub struct Installer {
  home: PathBuf,
}

/// The `AppImage` of a release, from its `latest-linux*.yml` manifest.
#[derive(Debug, PartialEq, Eq)]
struct Release {
  version: String,
  /// File name, like orca-linux.AppImage
  asset: String,
  /// Base64, as electron-builder writes it
  sha512: String,
}

impl Installer {
  pub fn new(home: PathBuf) -> Self {
    Self { home }
  }

  fn current_link(&self) -> PathBuf {
    self.home.join("current")
  }

  fn versions_dir(&self) -> PathBuf {
    self.home.join("versions")
  }

  /// The current install, if there is one with an `AppRun`.
  fn usable(&self) -> anyhow::Result<Option<PathBuf>> {
    let dir = match fs::canonicalize(self.current_link()) {
      Ok(dir) => dir,
      Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
      Err(err) => {
        return Err(err).with_context(|| format!("read {}", self.current_link().display()));
      }
    };
    Ok(dir.join("AppRun").try_exists()?.then_some(dir))
  }

  /// Whether there is a usable Orca install in `home`.
  pub fn is_installed(&self) -> anyhow::Result<bool> {
    Ok(self.usable()?.is_some())
  }

  /// Returns the current install, installing the latest Orca first if there is none.
  pub fn ensure_installed(&self) -> anyhow::Result<PathBuf> {
    if let Some(dir) = self.usable()? {
      return Ok(dir);
    }

    let _lock = self.lock()?;
    // Another portobello may have installed it while we waited for the lock
    if let Some(dir) = self.usable()? {
      return Ok(dir);
    }

    eprintln!(
      "Orca is not installed in {} yet, installing it",
      self.home.display()
    );
    self.install(&latest_release()?)?;
    self.usable()?.context("the new Orca install has no AppRun")
  }

  /// Installs the latest release when it's newer than the installed one, or always when
  /// `force` is set. An install whose version can't be read counts as out of date, so a
  /// broken install gets repaired.
  pub fn update(
    &self,
    force: bool,
  ) -> anyhow::Result<()> {
    let _lock = self.lock()?;

    eprintln!("Checking for the latest Orca release...");
    let release = latest_release()?;

    match self.installed_version() {
      Ok(None) => eprintln!("Installing Orca {}", release.version),
      Err(err) => eprintln!(
        "The installed Orca is unreadable ({err:#}), reinstalling {}",
        release.version
      ),
      Ok(Some(installed)) if force => eprintln!(
        "Reinstalling Orca {} (installed: {installed})",
        release.version
      ),
      Ok(Some(installed)) if !newer(&release.version, &installed) => {
        eprintln!("Orca {installed} is up to date (use --force to reinstall anyway)");
        self.prune();
        return Ok(());
      }
      Ok(Some(installed)) => eprintln!("Updating Orca {installed} -> {}", release.version),
    }
    self.install(&release)
  }

  /// Prints the installed and latest Orca versions.
  pub fn print_version(&self) -> anyhow::Result<()> {
    let installed = self.installed_version();
    let latest = latest_release();

    let installed_text = match &installed {
      Ok(Some(version)) => version.clone(),
      Ok(None) => "not installed".to_string(),
      Err(err) => format!("unreadable ({err:#})"),
    };
    let latest_text = match &latest {
      Ok(release) => release.version.as_str(),
      Err(_) => "unknown",
    };
    println!("orca {installed_text:<14} latest {latest_text}");

    let latest = latest.context("checking for the latest Orca release")?;
    let updatable = match &installed {
      Ok(Some(version)) => newer(&latest.version, version),
      _ => true,
    };
    if updatable {
      println!("An update is available, run `orca update` to install it.");
    } else {
      println!("Up to date.");
    }
    Ok(())
  }

  /// The Orca version recorded in the current install, or `None` without one.
  fn installed_version(&self) -> anyhow::Result<Option<String>> {
    let Some(dir) = self.usable()? else {
      return Ok(None);
    };
    let file = dir.join(STAMP_FILE);
    let data = fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
    match data.split_whitespace().collect::<Vec<_>>().as_slice() {
      ["orca", version] => Ok(Some((*version).to_string())),
      _ => anyhow::bail!("no orca version in {}", file.display()),
    }
  }

  /// Downloads the `AppImage` of `release`, checks its sha512, extracts it into a new
  /// directory under versions/ and points current at it. The caller must hold the lock.
  ///
  /// Nothing changes for an existing install until the very last step, the atomic swap
  /// of the current symlink, so a failed install leaves the old one working.
  fn install(
    &self,
    release: &Release,
  ) -> anyhow::Result<()> {
    let versions = self.versions_dir();
    fs::create_dir_all(&versions).map_err(|err| writable_error(&err, &self.home))?;

    // From the release's own tag (not /latest), so it matches the manifest we read
    let url = format!(
      "{RELEASES_URL}/download/v{}/{}",
      release.version, release.asset
    );
    eprintln!("Downloading {url}");
    let (app_image, sum) = download(&url, &self.home)?;
    if sum != release.sha512 {
      anyhow::bail!(
        "checksum mismatch for {}: expected sha512 {}, got {sum}",
        release.asset,
        release.sha512
      );
    }

    let staging = tempfile::Builder::new()
      .prefix(".staging-")
      .tempdir_in(&versions)
      .with_context(|| format!("create a folder in {}", versions.display()))?;

    eprintln!("Extracting...");
    extract_app_image(&app_image, staging.path())?;
    let root = staging.path().join("squashfs-root");
    if !root.join("AppRun").try_exists()? {
      anyhow::bail!("{} has no AppRun", release.asset);
    }
    fs::write(root.join(STAMP_FILE), format!("orca {}\n", release.version))?;
    // Other users must be able to run a shared install
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755))?;

    // A fresh directory for every install (even a reinstall of the same version), so a
    // running server's files are never replaced under it
    let id = staging
      .path()
      .file_name()
      .and_then(|name| name.to_str())
      .and_then(|name| name.strip_prefix(".staging-"))
      .context("unexpected staging folder name")?;
    let name = format!("{}-{id}", release.version);
    let dest = versions.join(&name);
    fs::rename(&root, &dest)
      .with_context(|| format!("move {} to {}", root.display(), dest.display()))?;
    self.set_current(&name)?;
    eprintln!("Installed Orca {} into {}", release.version, dest.display());

    self.prune();
    Ok(())
  }

  /// Atomically points the current symlink at versions/name.
  fn set_current(
    &self,
    name: &str,
  ) -> anyhow::Result<()> {
    let link = self.current_link();
    let tmp = self.home.join("current.new");
    remove_file_if_exists(&tmp)?;
    // Relative, so the home folder can be moved
    std::os::unix::fs::symlink(Path::new("versions").join(name), &tmp)
      .with_context(|| format!("create {}", tmp.display()))?;
    if let Err(err) = fs::rename(&tmp, &link) {
      let _ = fs::remove_file(&tmp);
      return Err(err).with_context(|| format!("replace {}", link.display()));
    }
    Ok(())
  }

  /// Removes every install except the current one, keeping those a running process
  /// still uses (a later update removes them). The caller must hold the lock, which
  /// also makes any leftover staging folder safe to remove.
  fn prune(&self) {
    // Without a current install there's nothing to compare against
    let Ok(link) = fs::read_link(self.current_link()) else {
      return;
    };
    let Some(current) = link.file_name() else {
      return;
    };
    // The physical path, as running processes see it (AppRun uses readlink -f)
    let Ok(versions) = fs::canonicalize(self.versions_dir()) else {
      return;
    };
    let Ok(entries) = fs::read_dir(&versions) else {
      return;
    };

    let candidates: Vec<PathBuf> = entries
      .filter_map(Result::ok)
      .filter(|entry| entry.file_name() != current)
      .map(|entry| entry.path())
      .collect();
    if candidates.is_empty() {
      return;
    }

    let used = used_dirs(&candidates);
    for dir in &candidates {
      if used.contains(dir) {
        eprintln!(
          "Keeping {} while Orca runs from it; restart Orca to use the new version",
          dir.display()
        );
        continue;
      }
      if let Err(err) = fs::remove_dir_all(dir) {
        eprintln!("orca: removing {}: {err}", dir.display());
      }
    }
  }

  /// Takes an exclusive lock on the home folder, so concurrent commands don't install
  /// at the same time. Dropping the file releases it.
  fn lock(&self) -> anyhow::Result<File> {
    fs::create_dir_all(&self.home).map_err(|err| writable_error(&err, &self.home))?;
    let path = self.home.join(".lock");
    let file = File::options()
      .create(true)
      .truncate(false)
      .read(true)
      .write(true)
      .open(&path)
      .map_err(|err| writable_error(&err, &self.home))?;
    match file.try_lock() {
      Ok(()) => {}
      Err(TryLockError::WouldBlock) => {
        eprintln!("Waiting for another portobello to finish installing Orca...");
        file
          .lock()
          .with_context(|| format!("lock {}", path.display()))?;
      }
      Err(TryLockError::Error(err)) => {
        return Err(err).with_context(|| format!("lock {}", path.display()));
      }
    }
    Ok(file)
  }
}

fn writable_error(
  err: &io::Error,
  home: &Path,
) -> anyhow::Error {
  if err.kind() == io::ErrorKind::PermissionDenied {
    anyhow::anyhow!(
      "can't write to {} (an install shared between users needs sudo): {err}",
      home.display()
    )
  } else {
    anyhow::anyhow!("can't write to {}: {err}", home.display())
  }
}

fn remove_file_if_exists(path: &Path) -> anyhow::Result<()> {
  match fs::remove_file(path) {
    Err(err) if err.kind() != io::ErrorKind::NotFound => {
      Err(err).with_context(|| format!("remove {}", path.display()))
    }
    _ => Ok(()),
  }
}

/// Which of `dirs` a running process uses, found by looking for a path inside them in
/// each process's executable and command line (Orca's Electron processes, its terminal
/// daemon and its CLI all run from their install directory).
fn used_dirs(dirs: &[PathBuf]) -> HashSet<PathBuf> {
  let mut used = HashSet::new();
  let Ok(procs) = fs::read_dir("/proc") else {
    return used;
  };
  let mut check = |path: &Path| {
    for dir in dirs {
      if path != dir && path.starts_with(dir) {
        used.insert(dir.clone());
      }
    }
  };

  for proc in procs.filter_map(Result::ok) {
    if !proc
      .file_name()
      .to_str()
      .is_some_and(|name| name.bytes().all(|b| b.is_ascii_digit()))
    {
      continue;
    }
    let proc = proc.path();
    // exe is only readable for our own processes (or as root); cmdline for all
    if let Ok(exe) = fs::read_link(proc.join("exe")) {
      let exe = exe.to_string_lossy();
      check(Path::new(exe.strip_suffix(" (deleted)").unwrap_or(&exe)));
    }
    if let Ok(cmdline) = fs::read(proc.join("cmdline")) {
      for arg in cmdline.split(|b| *b == 0) {
        check(Path::new(&*String::from_utf8_lossy(arg)));
      }
    }
  }
  used
}

/// Runs `app_image --appimage-extract` in `dir`, which unpacks it into
/// `dir/squashfs-root`. The `AppImage` has already passed its checksum.
fn extract_app_image(
  app_image: &Path,
  dir: &Path,
) -> anyhow::Result<()> {
  fs::set_permissions(app_image, fs::Permissions::from_mode(0o700))?;
  let status = Command::new(app_image)
    .arg("--appimage-extract")
    .current_dir(dir)
    .stdin(Stdio::null())
    // one line per file
    .stdout(Stdio::null())
    .status();
  match status {
    Ok(status) if status.success() => Ok(()),
    Ok(status) => anyhow::bail!("extract {}: {status}", app_image.display()),
    Err(err) if err.kind() == io::ErrorKind::PermissionDenied => anyhow::bail!(
      "extract {}: {err} (is its filesystem mounted noexec? set PORTOBELLO_HOME to a folder on another one)",
      app_image.display()
    ),
    Err(err) => Err(err).with_context(|| format!("extract {}", app_image.display())),
  }
}

/// Reads the manifest electron-builder publishes with each release.
fn latest_release() -> anyhow::Result<Release> {
  let (asset, manifest) = asset_name()?;
  let url = format!("{RELEASES_URL}/latest/download/{manifest}");
  let text = http::get(&url)?
    .text()
    .with_context(|| format!("read {url}"))?;
  let release = parse_manifest(&text).with_context(|| url.clone())?;
  if release.asset != asset {
    anyhow::bail!(
      "{url}: expected it to describe {asset}, not {:?}",
      release.asset
    );
  }
  Ok(release)
}

/// Reads the top-level (unindented) version, path and sha512 keys of a
/// `latest-linux.yml`, which describe the `AppImage`.
fn parse_manifest(text: &str) -> anyhow::Result<Release> {
  let mut release = Release {
    version: String::new(),
    asset: String::new(),
    sha512: String::new(),
  };
  for line in text.lines() {
    let Some((key, value)) = line.split_once(':') else {
      continue;
    };
    if key.is_empty() || key.starts_with([' ', '\t']) {
      continue;
    }
    let value = value.trim().trim_matches(['\'', '"']).to_string();
    match key {
      "version" => release.version = value,
      "path" => release.asset = value,
      "sha512" => release.sha512 = value,
      _ => {}
    }
  }
  if release.version.is_empty() || release.asset.is_empty() || release.sha512.is_empty() {
    anyhow::bail!(
      "missing version, path or sha512 (version={:?} path={:?})",
      release.version,
      release.asset
    );
  }
  if release.version.contains(['/', '\\']) || release.asset.contains(['/', '\\']) {
    anyhow::bail!(
      "unexpected version {:?} or path {:?}",
      release.version,
      release.asset
    );
  }
  Ok(release)
}

/// The `AppImage` for this CPU, and the manifest that describes it.
fn asset_name() -> anyhow::Result<(&'static str, &'static str)> {
  match std::env::consts::ARCH {
    "x86_64" => Ok(("orca-linux.AppImage", "latest-linux.yml")),
    "aarch64" => Ok(("orca-linux-arm64.AppImage", "latest-linux-arm64.yml")),
    arch => anyhow::bail!("Orca has no Linux build for {arch}"),
  }
}

/// Saves `url` to a temporary file in `dir` (removed when the returned path is
/// dropped), returning it and its base64 sha512.
fn download(
  url: &str,
  dir: &Path,
) -> anyhow::Result<(TempPath, String)> {
  let mut response = http::get(url)?;
  let total = response.content_length();

  let mut file = tempfile::Builder::new()
    .prefix(".download-")
    .tempfile_in(dir)
    .with_context(|| format!("create a file in {}", dir.display()))?;
  let mut hasher = Sha512::new();
  let mut progress = io::stderr().is_terminal().then(|| Progress::new(total));

  let mut buf = vec![0; 1 << 16];
  loop {
    let n = response
      .read(&mut buf)
      .with_context(|| format!("download {url}"))?;
    if n == 0 {
      break;
    }
    hasher.update(&buf[..n]);
    file.write_all(&buf[..n])?;
    if let Some(progress) = &mut progress {
      progress.add(n);
    }
  }
  if progress.is_some() {
    eprintln!();
  }
  file.flush()?;

  let sum = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
  // Closed, so it can be run (Linux refuses to run a file that is open for writing)
  Ok((file.into_temp_path(), sum))
}

/// Prints a download's progress on one terminal line.
struct Progress {
  total: Option<u64>,
  done: u64,
  shown: u64,
}

impl Progress {
  fn new(total: Option<u64>) -> Self {
    Self {
      total,
      done: 0,
      shown: 0,
    }
  }

  fn add(
    &mut self,
    n: usize,
  ) {
    self.done += n as u64;
    if self.done - self.shown < 1 << 20 && Some(self.done) != self.total {
      return;
    }
    self.shown = self.done;
    match self.total {
      Some(total) if total > 0 => eprint!(
        "\r  {} / {} MB ({}%)",
        self.done >> 20,
        total >> 20,
        self.done * 100 / total
      ),
      _ => eprint!("\r  {} MB", self.done >> 20),
    }
  }
}

/// Whether version `a` is newer than `b` by semver precedence (so 0.3.0 is newer than
/// 0.3.0-rc.2). If either doesn't parse, any difference counts as newer.
fn newer(
  a: &str,
  b: &str,
) -> bool {
  let parse = |v: &str| semver::Version::parse(v.strip_prefix('v').unwrap_or(v));
  match (parse(a), parse(b)) {
    (Ok(a), Ok(b)) => a.cmp_precedence(&b).is_gt(),
    _ => a != b,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parses_a_manifest() -> anyhow::Result<()> {
    let text = "version: 1.4.313\nfiles:\n  - url: orca-linux.AppImage\n    sha512: nested\n    size: 1\npath: orca-linux.AppImage\nsha512: 'abc+/=='\nreleaseDate: '2026-01-01T00:00:00.000Z'\n";
    assert_eq!(
      parse_manifest(text)?,
      Release {
        version: "1.4.313".to_string(),
        asset: "orca-linux.AppImage".to_string(),
        sha512: "abc+/==".to_string(),
      }
    );
    assert!(parse_manifest("version: 1.0.0\n").is_err());
    assert!(parse_manifest("version: ../1\npath: a\nsha512: b\n").is_err());
    Ok(())
  }

  #[test]
  fn compares_versions() {
    assert!(newer("1.4.314", "1.4.313"));
    assert!(newer("1.5.0", "1.5.0-rc.1"));
    assert!(!newer("1.4.313", "1.4.313"));
    assert!(!newer("1.4.312", "1.4.313"));
    assert!(newer("weird", "other"));
  }
}
