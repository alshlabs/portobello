//! `pi exec [args...]` runs pi itself, forwarding every argument, e.g. `pi exec --continue`
//! or `pi exec -p "fix the tests"`. Bare `pi` and `pi [args...]` are the same with no prefix.

use std::ffi::OsString;

use anyhow::Context;

use crate::cmd::pi::pi;
use crate::platform::exec::exec;

#[derive(Debug, Default, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct PiExecCommand {
  /// Arguments forwarded to pi
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(args: &PiExecCommand) -> anyhow::Result<()> {
  run(&args.args)
}

pub fn run(args: &[OsString]) -> anyhow::Result<()> {
  let node_dir = pi::ensure_installed()?;
  let mut cmd = pi::pi_command(&node_dir)?;
  cmd.args(args);
  match exec(&mut cmd).context("run pi")? {}
}
