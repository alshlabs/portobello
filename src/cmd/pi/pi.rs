use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;

use crate::platform::home;
use crate::platform::nodejs;
use crate::platform::npm;

const PI_PACKAGE: &str = "@earendil-works/pi-coding-agent";

/// Whether pi has been installed into `<PORTOBELLO_HOME>/pi`.
pub fn is_installed() -> anyhow::Result<bool> {
  node_dir()?.try_exists().context("check pi's nodejs folder")
}

/// Returns pi's Node.js folder, installing Node.js and pi there on first start.
pub fn ensure_installed() -> anyhow::Result<PathBuf> {
  let node_dir = node_dir()?;
  if !node_dir
    .try_exists()
    .with_context(|| format!("check {}", node_dir.display()))?
  {
    install(&node_dir)?;
  }
  Ok(node_dir)
}

/// Runs pi's own `pi update` with the bundled node/npm, waiting for it to finish:
/// pi itself and its extensions (`--all`), or everything including models when forced.
pub fn update(force: bool) -> anyhow::Result<()> {
  let node_dir = ensure_installed()?;
  let mut cmd = pi_command(&node_dir)?;
  cmd
    .arg("update")
    .env("PATH", nodejs::path_with_bin(&node_dir)?);
  if force {
    cmd.arg("--force");
  } else {
    cmd.arg("--all");
  }
  let status = cmd.status().context("run pi update")?;
  if !status.success() {
    anyhow::bail!("pi update exited with {status}");
  }
  Ok(())
}

fn node_dir() -> anyhow::Result<PathBuf> {
  Ok(home::cmd_home("pi")?.join("nodejs"))
}

/// `node <pi cli.js>`, with pi's own update check turned off.
pub fn pi_command(node_dir: &Path) -> anyhow::Result<Command> {
  let mut cmd = Command::new(nodejs::node_exe(node_dir));
  cmd
    .arg(resolve_bin(node_dir)?)
    .env("PI_SKIP_VERSION_CHECK", "1");
  Ok(cmd)
}

/// Pi's bundled SDK entry point, for scripts that use pi's own session code.
pub fn sdk_entry(node_dir: &Path) -> anyhow::Result<PathBuf> {
  package_file(node_dir, "index.js")
}

fn resolve_bin(node_dir: &Path) -> anyhow::Result<PathBuf> {
  let bin = npm::resolve_bin(node_dir, PI_PACKAGE).with_context(|| {
    format!(
      "Pi is missing from {}, delete that folder to reinstall it on the next start",
      node_dir.display()
    )
  })?;
  if !bin
    .try_exists()
    .with_context(|| format!("check {}", bin.display()))?
  {
    anyhow::bail!(
      "Pi is missing from {}, delete that folder to reinstall it on the next start",
      node_dir.display()
    );
  }
  Ok(bin)
}

fn package_file(
  node_dir: &Path,
  name: &str,
) -> anyhow::Result<PathBuf> {
  let mut file = nodejs::modules_dir(node_dir);
  file.extend(PI_PACKAGE.split('/'));
  file.extend(["dist", "bundle", name]);
  if !file
    .try_exists()
    .with_context(|| format!("check {}", file.display()))?
  {
    anyhow::bail!(
      "Pi is missing from {}, delete that folder to reinstall it on the next start",
      node_dir.display()
    );
  }
  Ok(file)
}

/// Installs Node.js into `node_dir` and Pi globally into that Node.js.
fn install(node_dir: &Path) -> anyhow::Result<()> {
  if let Some(parent) = node_dir.parent() {
    std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
  }
  nodejs::install(node_dir, |staging| {
    nodejs::npm(
      staging,
      &[],
      [
        "config",
        "set",
        "allow-scripts=protobufjs",
        "--location=global",
      ],
    )?;
    nodejs::npm(staging, &[], ["install", "-g", PI_PACKAGE])
  })
}
