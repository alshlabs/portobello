//! Runs `bento`, forwarding all arguments.
//!
//! TODO: implement. Nothing is downloaded or installed yet.

use std::ffi::OsString;

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct BentoCommand {
  /// Arguments forwarded to bento
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(_args: &BentoCommand) -> anyhow::Result<()> {
  anyhow::bail!("bento is not implemented yet")
}
