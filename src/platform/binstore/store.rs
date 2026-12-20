//! Versioned storage for tools that ship as one self-contained binary.
//!
//! ```text
//! <PORTOBELLO_HOME>/<cmd>/
//!   versions/<version>/<bin>[.exe]   never modified after install
//!   channels/<channel>               contains a version, e.g. "2.1.353"
//!   default                          the sticky channel
//! ```
//!
//! A version directory is complete or absent: it is built in a temp directory
//! inside `versions/` and renamed into place, so a running binary is never
//! touched by an install.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use sha2::Digest;
use sha2::Sha256;

use crate::platform::archive;
use crate::platform::home;
use crate::platform::http;

/// How the binary is packaged in the download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
  /// The download is the binary itself.
  Raw,
  /// The binary is the file named `<bin>[.exe]` in a .tar.gz, at any depth.
  TarGz,
  /// The binary is the file named `<bin>[.exe]` in a .zip, at any depth.
  Zip,
}

/// One downloadable build of a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
  /// Validated with [`validate_version`] before use.
  pub version: String,
  pub url: String,
  /// Hex SHA-256 of the downloaded file.
  pub sha256: String,
  /// Size of the downloaded file in bytes, checked when known.
  pub size: Option<u64>,
  pub format: Format,
}

#[derive(Debug)]
pub struct Store {
  root: PathBuf,
  bin: String,
}

impl Store {
  /// A store in `<PORTOBELLO_HOME>/<cmd>` holding binaries named `bin`.
  pub fn new(
    cmd: &str,
    bin: &str,
  ) -> anyhow::Result<Self> {
    Ok(Self::at(home::cmd_home(cmd)?, bin))
  }

  pub fn at(
    root: PathBuf,
    bin: &str,
  ) -> Self {
    Self {
      root,
      bin: format!("{bin}{}", std::env::consts::EXE_SUFFIX),
    }
  }

  /// Where the binary for version is (or would be) installed.
  pub fn binary(
    &self,
    version: &str,
  ) -> PathBuf {
    self.versions_dir().join(version).join(&self.bin)
  }

  /// The version channel points to, if it's installed and readable.
  pub fn channel_version(
    &self,
    channel: &str,
  ) -> anyhow::Result<Option<String>> {
    validate_name(channel)?;
    read_name(&self.channels_dir().join(channel))
      .map(|version| version.filter(|v| validate_version(v).is_ok()))
  }

  /// The channels that have been installed, sorted.
  pub fn installed_channels(&self) -> anyhow::Result<Vec<String>> {
    let dir = self.channels_dir();
    let entries = match fs::read_dir(&dir) {
      Ok(entries) => entries,
      Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
      Err(err) => return Err(err).with_context(|| format!("read {}", dir.display())),
    };
    let mut channels = Vec::new();
    for entry in entries {
      let entry = entry?;
      if !entry.file_type()?.is_file() {
        continue;
      }
      if let Some(name) = entry.file_name().to_str()
        && validate_name(name).is_ok()
      {
        channels.push(name.to_owned());
      }
    }
    channels.sort();
    Ok(channels)
  }

  /// The last channel saved with [`Store::set_default_channel`].
  pub fn default_channel(&self) -> anyhow::Result<Option<String>> {
    read_name(&self.root.join("default"))
      .map(|channel| channel.filter(|c| validate_name(c).is_ok()))
  }

  pub fn set_default_channel(
    &self,
    channel: &str,
  ) -> anyhow::Result<()> {
    validate_name(channel)?;
    write_atomic(&self.root, "default", channel)
  }

  /// Downloads release if it isn't installed (or `force` is set) and points
  /// channel at it. Returns the version channel pointed to before.
  pub fn install(
    &self,
    channel: &str,
    release: &Release,
    force: bool,
  ) -> anyhow::Result<Option<String>> {
    validate_name(channel)?;
    validate_version(&release.version)?;

    if force || !self.binary(&release.version).try_exists()? {
      eprintln!(
        "Downloading {} {} from {}",
        self.bin, release.version, release.url
      );
      let response = http::get(&release.url)?;
      self
        .add_version(response, release, force)
        .with_context(|| format!("install {}", release.url))?;
    }

    let previous = self.channel_version(channel)?;
    write_atomic(&self.channels_dir(), channel, &release.version)?;
    self.gc();
    Ok(previous)
  }

  /// Removes versions no channel points to, and versions replaced by `force`.
  /// Errors are ignored: a version that's still running on Windows can't be
  /// deleted, and the next GC will try again.
  pub fn gc(&self) {
    let Ok(channels) = self.installed_channels() else {
      return;
    };
    let keep: Vec<String> = channels
      .iter()
      .filter_map(|c| self.channel_version(c).ok().flatten())
      .collect();
    let Ok(entries) = fs::read_dir(self.versions_dir()) else {
      return;
    };
    for entry in entries.flatten() {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      // Leave in-progress installs (.staging-*) alone; they clean up after themselves
      let stale = if name.starts_with('.') {
        name.starts_with(".old-")
      } else {
        !keep.iter().any(|v| *v == name)
      };
      if stale {
        let _ = fs::remove_dir_all(entry.path());
      }
    }
  }

  /// Verifies the download in reader and moves it into `versions/<version>`.
  fn add_version(
    &self,
    mut reader: impl Read,
    release: &Release,
    force: bool,
  ) -> anyhow::Result<()> {
    let versions = self.versions_dir();
    fs::create_dir_all(&versions).with_context(|| format!("create {}", versions.display()))?;

    let download = tempfile::Builder::new()
      .prefix(".download-")
      .tempfile_in(&self.root)?;
    let mut writer = HashWriter {
      inner: download.as_file(),
      hasher: Sha256::new(),
      len: 0,
    };
    io::copy(&mut reader, &mut writer).context("download")?;
    writer.flush()?;
    let (len, sha256) = (writer.len, hex(writer.hasher));

    if let Some(size) = release.size
      && size != len
    {
      anyhow::bail!("size mismatch: expected {size} bytes, got {len}");
    }
    if !sha256.eq_ignore_ascii_case(release.sha256.trim()) {
      anyhow::bail!(
        "checksum mismatch: expected {}, got {sha256}",
        release.sha256
      );
    }

    let staging = tempfile::Builder::new()
      .prefix(".staging-")
      .tempdir_in(&versions)?;
    let bin = staging.path().join(&self.bin);
    match release.format {
      Format::Raw => {
        download.persist(&bin).map_err(|err| err.error)?;
      }
      Format::TarGz => archive::extract_tar_gz_file(download.reopen()?, &self.bin, &bin)?,
      Format::Zip => archive::extract_zip_file(download.reopen()?, &self.bin, &bin)?,
    }
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      fs::set_permissions(&bin, fs::Permissions::from_mode(0o755))?;
    }

    let target = versions.join(&release.version);
    if force && target.try_exists()? {
      let old = tempfile::Builder::new()
        .prefix(&format!(".old-{}-", release.version))
        .tempdir_in(&versions)?
        .keep();
      fs::remove_dir(&old)?;
      fs::rename(&target, &old).with_context(|| {
        format!(
          "move {} aside (is that version still running?)",
          target.display()
        )
      })?;
    }

    let staging = staging.keep();
    if let Err(err) = fs::rename(&staging, &target) {
      let _ = fs::remove_dir_all(&staging);
      // Another process installed the same version first: use theirs
      if !self.binary(&release.version).try_exists()? {
        return Err(err).with_context(|| format!("create {}", target.display()));
      }
    }
    Ok(())
  }

  fn versions_dir(&self) -> PathBuf {
    self.root.join("versions")
  }

  fn channels_dir(&self) -> PathBuf {
    self.root.join("channels")
  }
}

/// Checks version starts with `MAJOR.MINOR.PATCH` and is safe to use as a
/// folder name and in a URL.
pub fn validate_version(version: &str) -> anyhow::Result<()> {
  let safe = version
    .chars()
    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
  if !safe || semver::Version::parse(version).is_err() {
    anyhow::bail!("invalid version: {version:?}");
  }
  Ok(())
}

/// Channel names are used as file names.
fn validate_name(name: &str) -> anyhow::Result<()> {
  let safe = name
    .chars()
    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
  if name.is_empty() || !safe {
    anyhow::bail!("invalid channel name: {name:?}");
  }
  Ok(())
}

/// Reads a one-line file, `None` if it doesn't exist or is empty.
fn read_name(path: &Path) -> anyhow::Result<Option<String>> {
  match fs::read_to_string(path) {
    Ok(text) => Ok(Some(text.trim().to_owned()).filter(|t| !t.is_empty())),
    Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
    Err(err) => Err(err).with_context(|| format!("read {}", path.display())),
  }
}

/// Replaces `dir/name` with contents through a temp file and a rename.
fn write_atomic(
  dir: &Path,
  name: &str,
  contents: &str,
) -> anyhow::Result<()> {
  fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
  let mut file = tempfile::Builder::new().prefix(".tmp-").tempfile_in(dir)?;
  writeln!(file, "{contents}")?;
  let path = dir.join(name);
  file
    .persist(&path)
    .map_err(|err| err.error)
    .with_context(|| format!("write {}", path.display()))?;
  Ok(())
}

struct HashWriter<W> {
  inner: W,
  hasher: Sha256,
  len: u64,
}

impl<W: Write> Write for HashWriter<W> {
  fn write(
    &mut self,
    buf: &[u8],
  ) -> io::Result<usize> {
    let n = self.inner.write(buf)?;
    self.hasher.update(&buf[..n]);
    self.len += n as u64;
    Ok(n)
  }

  fn flush(&mut self) -> io::Result<()> {
    self.inner.flush()
  }
}

fn hex(hasher: Sha256) -> String {
  let mut out = String::with_capacity(64);
  for byte in hasher.finalize() {
    let _ = write!(out, "{byte:02x}");
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  const DATA: &[u8] = b"hello binary";

  fn sha256(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex(hasher)
  }

  fn release(version: &str) -> Release {
    Release {
      version: version.to_owned(),
      url: "file:///test".to_owned(),
      sha256: sha256(DATA),
      size: Some(DATA.len() as u64),
      format: Format::Raw,
    }
  }

  fn store() -> anyhow::Result<(tempfile::TempDir, Store)> {
    let dir = tempfile::tempdir()?;
    let store = Store::at(dir.path().join("tool"), "tool");
    fs::create_dir_all(dir.path().join("tool"))?;
    Ok((dir, store))
  }

  /// `install` without the network: add the version, then point the channel at it.
  fn install_local(
    store: &Store,
    channel: &str,
    release: &Release,
  ) -> anyhow::Result<()> {
    store.add_version(DATA, release, false)?;
    write_atomic(&store.channels_dir(), channel, &release.version)?;
    store.gc();
    Ok(())
  }

  #[test]
  fn channel_and_default_files_round_trip() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    assert_eq!(store.channel_version("latest")?, None);
    assert_eq!(store.default_channel()?, None);
    assert_eq!(store.installed_channels()?, Vec::<String>::new());

    write_atomic(&store.channels_dir(), "stable", "1.0.0")?;
    write_atomic(&store.channels_dir(), "latest", "1.1.0")?;
    store.set_default_channel("stable")?;

    assert_eq!(store.channel_version("latest")?.as_deref(), Some("1.1.0"));
    assert_eq!(store.installed_channels()?, ["latest", "stable"]);
    assert_eq!(store.default_channel()?.as_deref(), Some("stable"));
    Ok(())
  }

  #[test]
  fn ignores_garbage_in_pointer_files() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    write_atomic(&store.channels_dir(), "latest", "../../etc")?;
    write_atomic(&store.root, "default", "a/b")?;
    assert_eq!(store.channel_version("latest")?, None);
    assert_eq!(store.default_channel()?, None);
    assert!(store.channel_version("../x").is_err());
    Ok(())
  }

  #[test]
  fn installs_a_verified_binary() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    install_local(&store, "latest", &release("1.0.0"))?;
    let bin = store.binary("1.0.0");
    assert_eq!(fs::read(&bin)?, DATA);
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      assert_eq!(fs::metadata(&bin)?.permissions().mode() & 0o777, 0o755);
    }
    Ok(())
  }

  #[test]
  fn rejects_a_bad_checksum_or_size() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    let mut bad_sha = release("1.0.0");
    bad_sha.sha256 = sha256(b"something else");
    assert!(store.add_version(DATA, &bad_sha, false).is_err());

    let mut bad_size = release("1.0.0");
    bad_size.size = Some(1);
    assert!(store.add_version(DATA, &bad_size, false).is_err());

    // Nothing left behind: no version, no staging dirs, no downloads
    assert!(fs::read_dir(store.versions_dir())?.next().is_none());
    let leftovers: Vec<_> = fs::read_dir(&store.root)?
      .flatten()
      .filter(|e| e.file_name() != "versions")
      .collect();
    assert!(leftovers.is_empty());
    Ok(())
  }

  #[test]
  fn existing_version_is_kept_unless_forced() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    let release = release("1.0.0");
    store.add_version(DATA, &release, false)?;
    fs::write(store.binary("1.0.0"), b"marker")?;

    // A second install of the same version (e.g. a racing process) keeps the first
    store.add_version(DATA, &release, false)?;
    assert_eq!(fs::read(store.binary("1.0.0"))?, b"marker");

    store.add_version(DATA, &release, true)?;
    assert_eq!(fs::read(store.binary("1.0.0"))?, DATA);

    // The replaced copy is moved aside, then GC removes it
    write_atomic(&store.channels_dir(), "latest", "1.0.0")?;
    store.gc();
    let names: Vec<_> = fs::read_dir(store.versions_dir())?
      .flatten()
      .map(|e| e.file_name())
      .collect();
    assert_eq!(names, ["1.0.0"]);
    Ok(())
  }

  #[test]
  fn gc_keeps_only_referenced_versions() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    install_local(&store, "stable", &release("1.0.0"))?;
    install_local(&store, "latest", &release("1.1.0"))?;
    assert!(store.binary("1.0.0").exists());
    assert!(store.binary("1.1.0").exists());

    install_local(&store, "latest", &release("1.2.0"))?;
    assert!(store.binary("1.0.0").exists());
    assert!(!store.binary("1.1.0").exists());
    assert!(store.binary("1.2.0").exists());

    // Two channels on one version share it
    install_local(&store, "stable", &release("1.2.0"))?;
    assert!(!store.binary("1.0.0").exists());
    assert!(store.binary("1.2.0").exists());
    Ok(())
  }

  #[test]
  fn installs_from_an_archive() -> anyhow::Result<()> {
    let (_dir, store) = store()?;
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(gz);
    let mut header = tar::Header::new_gnu();
    header.set_size(DATA.len() as u64);
    header.set_cksum();
    builder.append_data(&mut header, &store.bin, DATA)?;
    let archive = builder.into_inner()?.finish()?;

    let release = Release {
      sha256: sha256(&archive),
      size: None,
      format: Format::TarGz,
      ..release("1.0.0")
    };
    store.add_version(archive.as_slice(), &release, false)?;
    assert_eq!(fs::read(store.binary("1.0.0"))?, DATA);
    Ok(())
  }

  #[test]
  fn validates_versions() {
    assert!(validate_version("2.1.353").is_ok());
    assert!(validate_version("1.0.0-beta.1").is_ok());
    assert!(validate_version("1.0").is_err());
    assert!(validate_version("v1.0.0").is_err());
    assert!(validate_version("1.0.0/../x").is_err());
    assert!(validate_version("<html>").is_err());
  }
}
