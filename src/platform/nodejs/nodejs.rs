//! A private Node.js install, kept in a folder of its own (e.g. `<PORTOBELLO_HOME>/pi/nodejs`)
//! so it never conflicts with a global Node.js or a version manager.
//!
//! ```text
//! <node_dir>/bin/node                    (Windows: <node_dir>/node.exe)
//! <node_dir>/lib/node_modules/<package>  (Windows: <node_dir>/node_modules/<package>)
//! ```

use std::env;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context;

use crate::platform::archive;
use crate::platform::http;

/// Downloads the latest Node.js LTS into `node_dir`, then runs `setup` on it
/// (e.g. to `npm install -g` a package into it), replacing any install already there.
///
/// Everything happens in a staging directory that replaces `node_dir` only once it
/// all succeeded, so a failed install doesn't leave a half-finished `node_dir` behind
/// that a later run would mistake for a working one (and a failed reinstall keeps the
/// old one working). npm's command links are relative, so they survive the rename.
pub fn install(
  node_dir: &Path,
  setup: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
  let target = Target::current()?;
  let version = latest_lts()?;

  let mut staging = node_dir.as_os_str().to_owned();
  staging.push(".partial");
  let staging = StagingDir::new(PathBuf::from(staging))?;

  let url = format!(
    "https://nodejs.org/download/release/{version}/node-{version}-{}-{}.{}",
    target.platform,
    target.arch,
    target.ext(),
  );
  eprintln!(
    "Downloading Node.js {version} ({}-{})",
    target.platform, target.arch
  );
  let response = http::get(&url)?;

  match target.archive {
    Archive::TarGz => archive::extract_tar_gz(response, &staging.0),
    Archive::Zip => {
      // zip needs to seek, so download to a temporary file first
      let mut file = tempfile::tempfile()?;
      io::copy(&mut { response }, &mut file).with_context(|| format!("download {url}"))?;
      archive::extract_zip(file, &staging.0)
    }
  }
  .context("extract Node.js")?;

  setup(&staging.0)?;
  replace_dir(&staging.0, node_dir)
}

/// Moves `from` to `to`. An existing `to` is moved aside rather than deleted first,
/// so it can be put back if the move fails.
fn replace_dir(
  from: &Path,
  to: &Path,
) -> anyhow::Result<()> {
  let mut old = to.as_os_str().to_owned();
  old.push(".old");
  let old = PathBuf::from(old);

  remove_dir_if_exists(&old)?;
  match fs::rename(to, &old) {
    Err(err) if err.kind() != io::ErrorKind::NotFound => {
      return Err(err).with_context(|| format!("move {} to {}", to.display(), old.display()));
    }
    _ => {}
  }
  if let Err(err) = fs::rename(from, to) {
    let _ = fs::rename(&old, to);
    return Err(err).with_context(|| format!("move {} to {}", from.display(), to.display()));
  }
  remove_dir_if_exists(&old)
}

fn remove_dir_if_exists(path: &Path) -> anyhow::Result<()> {
  match fs::remove_dir_all(path) {
    Err(err) if err.kind() != io::ErrorKind::NotFound => {
      Err(err).with_context(|| format!("remove {}", path.display()))
    }
    _ => Ok(()),
  }
}

/// Extra environment variables for npm and the commands it starts.
pub type Envs = [(&'static str, PathBuf)];

/// Runs the npm of the Node.js install in `node_dir`, with that install first on PATH.
/// npm's stdout goes to stderr, so install output doesn't mix into a command's own output.
pub fn npm<I, S>(
  node_dir: &Path,
  envs: &Envs,
  args: I,
) -> anyhow::Result<()>
where
  I: IntoIterator<Item = S>,
  S: AsRef<OsStr>,
{
  let (mut cmd, display) = npm_command(node_dir, envs, args)?;
  eprintln!("npm {display}");

  let status = cmd
    .stdin(Stdio::inherit())
    .stdout(io::stderr())
    .stderr(Stdio::inherit())
    .status()
    .with_context(|| format!("npm {display}"))?;

  if !status.success() {
    anyhow::bail!("npm {display}: {status}");
  }
  Ok(())
}

/// Runs the npm of the Node.js install in `node_dir` and returns its trimmed stdout.
pub fn npm_output<I, S>(
  node_dir: &Path,
  envs: &Envs,
  args: I,
) -> anyhow::Result<String>
where
  I: IntoIterator<Item = S>,
  S: AsRef<OsStr>,
{
  let (mut cmd, display) = npm_command(node_dir, envs, args)?;

  let output = cmd
    .stdin(Stdio::null())
    .stderr(Stdio::inherit())
    .output()
    .with_context(|| format!("npm {display}"))?;

  if !output.status.success() {
    anyhow::bail!("npm {display}: {}", output.status);
  }
  Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `node npm-cli.js <args>` with this install first on PATH, and the args for messages.
fn npm_command<I, S>(
  node_dir: &Path,
  envs: &Envs,
  args: I,
) -> anyhow::Result<(Command, String)>
where
  I: IntoIterator<Item = S>,
  S: AsRef<OsStr>,
{
  let args: Vec<OsString> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
  let display = args
    .iter()
    .map(|a| a.to_string_lossy())
    .collect::<Vec<_>>()
    .join(" ");

  let mut cmd = Command::new(node_exe(node_dir));
  cmd
    .arg(npm_cli(node_dir))
    .args(&args)
    .env("PATH", path_with_bin(node_dir)?)
    .envs(envs.iter().map(|(key, value)| (key, value)));
  Ok((cmd, display))
}

/// Where node and npm live inside a Node.js install.
pub fn bin_dir(node_dir: &Path) -> PathBuf {
  if cfg!(windows) {
    node_dir.to_path_buf()
  } else {
    node_dir.join("bin")
  }
}

/// The node executable of a Node.js install.
pub fn node_exe(node_dir: &Path) -> PathBuf {
  if cfg!(windows) {
    bin_dir(node_dir).join("node.exe")
  } else {
    bin_dir(node_dir).join("node")
  }
}

/// Where npm puts global packages: `<prefix>/lib/node_modules`, except on
/// Windows where it's `<prefix>/node_modules`.
pub fn modules_dir(node_dir: &Path) -> PathBuf {
  if cfg!(windows) {
    node_dir.join("node_modules")
  } else {
    node_dir.join("lib").join("node_modules")
  }
}

/// npm's own entry script, the same on every OS (no npm.cmd on Windows).
pub fn npm_cli(node_dir: &Path) -> PathBuf {
  modules_dir(node_dir)
    .join("npm")
    .join("bin")
    .join("npm-cli.js")
}

/// The current PATH with this install's bin directory first.
pub fn path_with_bin(node_dir: &Path) -> anyhow::Result<OsString> {
  let current = env::var_os("PATH").unwrap_or_default();
  let paths = std::iter::once(bin_dir(node_dir)).chain(env::split_paths(&current));
  Ok(env::join_paths(paths)?)
}

/// Returns the newest version in index.tab whose LTS column (the 10th) isn't "-".
fn latest_lts() -> anyhow::Result<String> {
  let response = http::get("https://nodejs.org/dist/index.tab")?;

  // The first line is the header
  for line in BufReader::new(response).lines().skip(1) {
    let line = line?;
    let fields: Vec<&str> = line.split('\t').collect();
    if fields.len() >= 10 && fields[9] != "-" {
      return Ok(fields[0].to_owned());
    }
  }

  anyhow::bail!("failed to determine latest Node.js LTS version")
}

enum Archive {
  TarGz,
  Zip,
}

/// This build's OS and CPU, as named in Node.js download URLs.
struct Target {
  platform: &'static str,
  arch: &'static str,
  archive: Archive,
}

impl Target {
  fn current() -> anyhow::Result<Self> {
    let (platform, archive) = match env::consts::OS {
      "linux" => ("linux", Archive::TarGz),
      "macos" => ("darwin", Archive::TarGz),
      "windows" => ("win", Archive::Zip),
      os => anyhow::bail!("unsupported OS: {os}"),
    };
    let arch = match env::consts::ARCH {
      "x86_64" => "x64",
      "aarch64" => "arm64",
      arch => anyhow::bail!("unsupported architecture: {arch}"),
    };
    Ok(Self {
      platform,
      arch,
      archive,
    })
  }

  fn ext(&self) -> &'static str {
    match self.archive {
      Archive::TarGz => "tar.gz",
      Archive::Zip => "zip",
    }
  }
}

/// A fresh, empty directory that is deleted again when dropped (if still there).
struct StagingDir(PathBuf);

impl StagingDir {
  fn new(path: PathBuf) -> anyhow::Result<Self> {
    remove_dir_if_exists(&path)?;
    fs::create_dir_all(&path).with_context(|| format!("create {}", path.display()))?;
    Ok(Self(path))
  }
}

impl Drop for StagingDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}
