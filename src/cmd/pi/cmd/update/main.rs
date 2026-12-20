//! `pi update [args...]` runs pi's own `pi update`, forwarding every argument. The bundled
//! node and npm come first on `PATH`, so pi updates itself inside `<PORTOBELLO_HOME>/pi`.

use std::ffi::OsString;

use anyhow::Context;

use crate::cmd::pi::pi;
use crate::platform::exec::exec;
use crate::platform::nodejs;

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct PiUpdateCommand {
  /// Arguments forwarded to `pi update`
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(args: &PiUpdateCommand) -> anyhow::Result<()> {
  let node_dir = pi::ensure_installed()?;
  let mut cmd = pi::pi_command(&node_dir)?;
  cmd
    .arg("update")
    .args(&args.args)
    .env("PATH", nodejs::path_with_bin(&node_dir)?);
  match exec(&mut cmd).context("run pi update")? {}
}
