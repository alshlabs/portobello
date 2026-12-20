//! `pi npm [args...]` runs the npm of pi's bundled Node.js, with its bin folder first on `PATH`.

use std::ffi::OsString;
use std::process::Command;

use anyhow::Context;

use crate::cmd::pi::pi;
use crate::platform::exec::exec;
use crate::platform::nodejs;

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct PiNpmCommand {
  /// Arguments forwarded to npm
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(args: &PiNpmCommand) -> anyhow::Result<()> {
  let node_dir = pi::ensure_installed()?;
  let node = nodejs::node_exe(&node_dir);
  let mut cmd = Command::new(&node);
  cmd
    .arg(nodejs::npm_cli(&node_dir))
    .args(&args.args)
    .env("PATH", nodejs::path_with_bin(&node_dir)?);
  match exec(&mut cmd).with_context(|| format!("run {}", node.display()))? {}
}
