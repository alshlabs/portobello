//! Runs Lightpanda, forwarding all arguments.
//!
//! Binaries are downloaded from Lightpanda's GitHub releases and kept in
//! `<PORTOBELLO_HOME>/lightpanda` (see `platform::binstore`). Lightpanda's own
//! config, if any, stays where it puts it.
//!
//! - `lightpanda [args...]` runs lightpanda, installing the newest release first if needed.
//! - `lightpanda update [--force | --check]` updates it (or only checks). `upgrade` is the same.
//!   `portobello update` runs the same update when lightpanda is installed.
//!
//! Only Linux and macOS are supported; Windows returns an error.

use std::ffi::OsString;
#[cfg(not(target_os = "windows"))]
use std::process::Command;

#[cfg(not(target_os = "windows"))]
use clap::Parser;

/// The only channel: stable GitHub releases.
#[cfg(not(target_os = "windows"))]
pub const CHANNEL: &str = "latest";

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub struct LightpandaCommand {
  /// Arguments forwarded to lightpanda, or `update [--force | --check]` to update it
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

#[cfg(not(target_os = "windows"))]
pub fn main(args: &LightpandaCommand) -> anyhow::Result<()> {
  use anyhow::Context;

  use super::cmd::update;
  use super::release;
  use crate::platform::binstore::Store;
  use crate::platform::exec::exec;

  let store = Store::new("lightpanda", "lightpanda")?;

  if let Some(sub @ ("update" | "upgrade")) = args.args.first().and_then(|a| a.to_str()) {
    let update_args = update::LightpandaUpdateCommand::parse_from(
      std::iter::once(OsString::from(format!("lightpanda {sub}")))
        .chain(args.args[1..].iter().cloned()),
    );
    return update::main(&store, &update_args);
  }

  let version = match store.channel_version(CHANNEL)? {
    Some(version) if store.binary(&version).try_exists()? => version,
    _ => {
      let release = release::fetch()?;
      store.install(CHANNEL, &release, false)?;
      release.version
    }
  };

  let bin = store.binary(&version);
  let mut cmd = Command::new(&bin);
  cmd.args(&args.args);
  match exec(&mut cmd).with_context(|| format!("run {}", bin.display()))? {}
}

#[cfg(target_os = "windows")]
pub fn main(_args: &LightpandaCommand) -> anyhow::Result<()> {
  anyhow::bail!("lightpanda is only supported on Linux and macOS")
}

/// Whether lightpanda has been installed into `<PORTOBELLO_HOME>/lightpanda`.
#[cfg(not(target_os = "windows"))]
pub fn is_installed() -> anyhow::Result<bool> {
  use crate::platform::binstore::Store;

  let store = Store::new("lightpanda", "lightpanda")?;
  Ok(store.channel_version(CHANNEL)?.is_some())
}

#[cfg(target_os = "windows")]
pub fn is_installed() -> anyhow::Result<bool> {
  Ok(false)
}

/// Installs the newest release if it's newer than the installed one, or always when
/// `force` is set.
#[cfg(not(target_os = "windows"))]
pub fn update(force: bool) -> anyhow::Result<()> {
  use super::cmd::update;
  use crate::platform::binstore::Store;

  let store = Store::new("lightpanda", "lightpanda")?;
  let args = update::LightpandaUpdateCommand {
    force,
    check: false,
    target: None,
  };
  update::main(&store, &args)
}

#[cfg(target_os = "windows")]
pub fn update(_force: bool) -> anyhow::Result<()> {
  anyhow::bail!("lightpanda is only supported on Linux and macOS")
}
