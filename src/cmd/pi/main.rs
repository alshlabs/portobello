//! Runs the Pi CLI with a portable Node.js, forwarding all arguments.
//!
//! Node.js and Pi live in `<PORTOBELLO_HOME>/pi`:
//!
//! ```text
//! <PORTOBELLO_HOME>/pi/nodejs/bin/node   (Windows: nodejs/node.exe)
//! <PORTOBELLO_HOME>/pi/nodejs/lib/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js
//!                                        (Windows: nodejs/node_modules/...)
//! ```
//!
//! On first start, when `<PORTOBELLO_HOME>/pi/nodejs` doesn't exist, Node.js and Pi are
//! installed there.
//!
//! `pi portable node ...` and `pi portable npm ...` run that Node.js and npm directly.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use anyhow::Context;

use crate::platform::exec::exec;
use crate::platform::home;
use crate::platform::nodejs;

const PI_PACKAGE: &str = "@earendil-works/pi-coding-agent";

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct PiCommand {
  /// Arguments forwarded to pi, or `portable <node|npm> [args...]` to run its Node.js/npm
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

enum Target {
  Pi,
  Node,
  Npm,
}

pub fn main(args: &PiCommand) -> anyhow::Result<()> {
  let node_dir = home::cmd_home("pi")?.join("nodejs");
  let args = args.args.as_slice();
  let first = args.first().and_then(|a| a.to_str());

  // `pi portable <node|npm> ...` runs the local node/npm directly
  let target = match (first, args.get(1).and_then(|a| a.to_str())) {
    (Some("portable"), Some("node")) => Target::Node,
    (Some("portable"), Some("npm")) => Target::Npm,
    (Some("portable"), _) => anyhow::bail!("usage: pi portable <node|npm> [args...]"),
    _ => Target::Pi,
  };

  // First start: install Node.js and Pi, whatever the command
  if !node_dir
    .try_exists()
    .with_context(|| format!("check {}", node_dir.display()))?
  {
    install(&node_dir)?;
  }

  let node = nodejs::node_exe(&node_dir);
  let mut cmd = Command::new(&node);
  match target {
    Target::Node => cmd.args(&args[2..]),
    Target::Npm => cmd.arg(nodejs::npm_cli(&node_dir)).args(&args[2..]),
    Target::Pi => {
      let cli = pi_cli(&node_dir);
      if !cli.try_exists()? {
        anyhow::bail!(
          "Pi is missing from {}, delete that folder to reinstall it on the next start",
          node_dir.display()
        );
      }
      cmd.arg(cli).args(args)
    }
  };

  // portable and update use the local node/npm first, including anything they start
  if !matches!(target, Target::Pi) || first == Some("update") {
    cmd.env("PATH", nodejs::path_with_bin(&node_dir)?);
  }

  match exec(&mut cmd).with_context(|| format!("run {}", node.display()))? {}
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

/// Pi's entry script inside the global `node_modules` of `node_dir`.
fn pi_cli(node_dir: &Path) -> std::path::PathBuf {
  let mut cli = nodejs::modules_dir(node_dir);
  cli.extend(PI_PACKAGE.split('/'));
  cli.extend(["dist", "bundle", "cli.js"]);
  cli
}
