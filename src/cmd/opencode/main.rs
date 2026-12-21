//! Runs opencode, forwarding all arguments.
//!
//! The binary is downloaded from opencode's GitHub releases and kept in
//! `<PORTOBELLO_HOME>/opencode` (see `platform::binstore`). opencode's own
//! config and data stay in their normal locations.
//!
//! - `opencode [args...]` runs opencode, installing it first if needed.
//! - `opencode update [--force | --check]` updates it (or only checks). `upgrade` is the same, since
//!   opencode's own `upgrade` would install outside `PORTOBELLO_HOME`.
//!   `portobello update` runs the same update when opencode is installed.

use std::ffi::OsString;
use std::process::Command;

use anyhow::Context;
use clap::Parser;

use super::cmd::update;
use super::release;
use crate::platform::binstore::Store;
use crate::platform::exec::exec;

/// The only channel: stable GitHub releases.
pub const CHANNEL: &str = "latest";

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct OpencodeCommand {
  /// Arguments forwarded to opencode, or `update [--force | --check]` to update it
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(args: &OpencodeCommand) -> anyhow::Result<()> {
  let store = Store::new("opencode", "opencode")?;

  if let Some(sub @ ("update" | "upgrade")) = args.args.first().and_then(|a| a.to_str()) {
    let update_args = update::OpencodeUpdateCommand::parse_from(
      std::iter::once(OsString::from(format!("opencode {sub}")))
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
  // opencode's own updater would install a second copy outside PORTOBELLO_HOME
  cmd.args(&args.args).env("OPENCODE_DISABLE_AUTOUPDATE", "1");
  match exec(&mut cmd).with_context(|| format!("run {}", bin.display()))? {}
}

/// Whether opencode has been installed into `<PORTOBELLO_HOME>/opencode`.
pub fn is_installed() -> anyhow::Result<bool> {
  let store = Store::new("opencode", "opencode")?;
  Ok(store.channel_version(CHANNEL)?.is_some())
}

/// Installs the newest stable release if it's newer than the installed one, or always
/// when `force` is set.
pub fn update(force: bool) -> anyhow::Result<()> {
  let store = Store::new("opencode", "opencode")?;
  let release = release::fetch()?;
  let version = &release.version;
  match store.install(CHANNEL, &release, force)? {
    None => println!("opencode: {version} (installed)"),
    Some(previous) if previous == *version => {
      if force {
        println!("opencode: {version} (reinstalled)");
      } else {
        println!("opencode: {version} (up to date)");
      }
    }
    Some(previous) => println!("opencode: {previous} → {version}"),
  }
  Ok(())
}
