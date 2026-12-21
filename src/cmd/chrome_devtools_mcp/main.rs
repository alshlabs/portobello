//! Runs the `chrome-devtools-mcp` MCP server with a portable Node.js,
//! forwarding all arguments.
//!
//! Node.js and the package live in `<PORTOBELLO_HOME>/chrome-devtools-mcp`:
//!
//! ```text
//! <PORTOBELLO_HOME>/chrome-devtools-mcp/nodejs/bin/node   (Windows: nodejs/node.exe)
//! <PORTOBELLO_HOME>/chrome-devtools-mcp/nodejs/lib/node_modules/chrome-devtools-mcp
//!                                                         (Windows: nodejs/node_modules/...)
//! <PORTOBELLO_HOME>/chrome-devtools-mcp/npm-cache
//! ```
//!
//! On first start, when `<PORTOBELLO_HOME>/chrome-devtools-mcp/nodejs` doesn't exist,
//! Node.js is installed there and the package is installed globally into it.
//!
//! - `chrome-devtools-mcp [args...]` runs the server, installing it first if needed.
//! - `chrome-devtools-mcp update [--force | --check]` updates it (or only checks).
//!   `upgrade` is the same.
//!   An update replaces the whole Node.js install with a fresh LTS and a new global
//!   `npm install`. `portobello update` runs the same update when it is installed.

use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;
use clap::Parser;

use super::cmd::update;
use crate::platform::exec::exec;
use crate::platform::home;
use crate::platform::nodejs;
use crate::platform::npm;

pub(crate) const PACKAGE: &str = "chrome-devtools-mcp";

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct ChromeDevtoolsMcpCommand {
  /// Arguments forwarded to chrome-devtools-mcp, or `update [--force | --check]` to update it
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(args: &ChromeDevtoolsMcpCommand) -> anyhow::Result<()> {
  let home = home::cmd_home(PACKAGE)?;
  let node_dir = home.join("nodejs");
  let envs = envs(&home);
  let args = args.args.as_slice();

  // The package has no `update` subcommand of its own, so `update` is always ours
  if let Some(sub @ ("update" | "upgrade")) = args.first().and_then(|a| a.to_str()) {
    let update_args = update::ChromeDevtoolsMcpUpdateCommand::parse_from(
      std::iter::once(OsString::from(format!("{PACKAGE} {sub}"))).chain(args[1..].iter().cloned()),
    );
    return update::main(&home, &node_dir, &envs, &update_args);
  }

  let fresh_install = !node_dir
    .try_exists()
    .with_context(|| format!("check {}", node_dir.display()))?;
  if fresh_install {
    install(&node_dir, &envs)?;
  }

  let node = nodejs::node_exe(&node_dir);
  let entry = match npm::resolve_bin(&node_dir, PACKAGE) {
    Ok(entry) if entry.try_exists()? => entry,
    _ => anyhow::bail!(
      "{PACKAGE} is missing from {}, run `{PACKAGE} update` or delete {} to reinstall it",
      node_dir.display(),
      home.display()
    ),
  };
  let mut cmd = Command::new(&node);
  cmd
    .arg(&entry)
    .args(args)
    .env("PATH", nodejs::path_with_bin(&node_dir)?);

  match exec(&mut cmd).with_context(|| format!("run {}", node.display()))? {}
}

/// Whether chrome-devtools-mcp has been installed into `<PORTOBELLO_HOME>/chrome-devtools-mcp`.
pub fn is_installed() -> anyhow::Result<bool> {
  let node_dir = home::cmd_home(PACKAGE)?.join("nodejs");
  node_dir
    .try_exists()
    .with_context(|| format!("check {}", node_dir.display()))
}

/// Reinstalls Node.js LTS and the package if npm has a newer version, or always when
/// `force` is set.
pub fn update(force: bool) -> anyhow::Result<()> {
  let home = home::cmd_home(PACKAGE)?;
  let node_dir = home.join("nodejs");
  update::install_if_needed(&home, &node_dir, &envs(&home), force)
}

/// Keeps npm's machine-wide files in `home`.
pub(crate) fn envs(home: &Path) -> Vec<(&'static str, PathBuf)> {
  vec![("npm_config_cache", home.join("npm-cache"))]
}

/// Installs the latest Node.js LTS into `node_dir` and the package globally into it,
/// replacing any install already there.
pub(crate) fn install(
  node_dir: &Path,
  envs: &[(&'static str, PathBuf)],
) -> anyhow::Result<()> {
  nodejs::install(node_dir, |staging| {
    nodejs::npm(staging, envs, ["install", "-g", PACKAGE])
  })
}

/// The package inside the global `node_modules` of `node_dir`.
pub(crate) fn package_dir(node_dir: &Path) -> PathBuf {
  let mut dir = nodejs::modules_dir(node_dir);
  dir.push(PACKAGE);
  dir
}

#[cfg(test)]
mod tests {
  use super::*;

  fn forwarded(args: &[&str]) -> Vec<OsString> {
    ChromeDevtoolsMcpCommand::parse_from(
      std::iter::once("chrome-devtools-mcp").chain(args.iter().copied()),
    )
    .args
  }

  #[test]
  fn update_is_parsed_by_us() -> anyhow::Result<()> {
    let args = forwarded(&["update", "--check"]);
    let update_args = update::ChromeDevtoolsMcpUpdateCommand::try_parse_from(
      std::iter::once(OsString::from("chrome-devtools-mcp update"))
        .chain(args[1..].iter().cloned()),
    )?;
    assert!(update_args.check);
    assert!(!update_args.force);
    Ok(())
  }

  #[test]
  fn rejects_force_with_check() {
    assert!(
      update::ChromeDevtoolsMcpUpdateCommand::try_parse_from([
        "chrome-devtools-mcp update",
        "--force",
        "--check"
      ])
      .is_err()
    );
  }

  #[test]
  fn other_args_are_forwarded() {
    assert_eq!(
      forwarded(&["--browser-url", "u", "update"]),
      ["--browser-url", "u", "update"].map(OsString::from)
    );
  }
}
