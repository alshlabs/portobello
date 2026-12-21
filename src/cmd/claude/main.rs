//! Runs Claude Code, forwarding all arguments.
//!
//! Binaries are downloaded from Anthropic per release channel and kept in
//! `<PORTOBELLO_HOME>/claude` (see `platform::binstore`). Claude's own
//! config stays in its normal location (`~/.claude`).
//!
//! - `claude [--channel latest|stable] [args...]` runs claude, installing the
//!   channel first if needed. An explicit `--channel` becomes the default.
//! - `claude [--channel C] update [--channel C] [--force | --check]` updates (or only checks) the channel,
//!   or every installed channel. `upgrade` is the same, matching claude's alias.
//!   `portobello update` updates every installed channel.

use std::ffi::OsString;
use std::process::Command;

use anyhow::Context;
use clap::Parser;
use clap::ValueEnum;

use super::channel::CHANNEL_ENV;
use super::channel::Channel;
use super::cmd::update;
use super::release;
use crate::platform::binstore::Store;
use crate::platform::exec::exec;

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct ClaudeCommand {
  /// Arguments forwarded to claude, optionally led by `--channel <latest|stable>`,
  /// or `update [--channel C] [--force | --check]` to update the installed channels
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

pub fn main(args: &ClaudeCommand) -> anyhow::Result<()> {
  let (channel_flag, rest) = split_channel(&args.args)?;
  let store = Store::new("claude", "claude")?;

  // Claude's own `update`/`upgrade` would install outside PORTOBELLO_HOME
  if matches!(
    rest.first().and_then(|a| a.to_str()),
    Some("update" | "upgrade")
  ) {
    let update_args = update::ClaudeUpdateCommand::parse_from(
      std::iter::once(OsString::from("claude update")).chain(rest[1..].iter().cloned()),
    );
    return update::main(&store, &update_args, channel_flag);
  }

  let env = std::env::var(CHANNEL_ENV).ok();
  let default = store.default_channel()?;
  let channel = Channel::resolve(channel_flag, env.as_deref(), default.as_deref())?;
  if channel_flag.is_some() {
    store.set_default_channel(channel.as_str())?;
  }

  let version = match store.channel_version(channel.as_str())? {
    Some(version) if store.binary(&version).try_exists()? => version,
    _ => {
      let release = release::fetch(channel)?;
      store.install(channel.as_str(), &release, false)?;
      release.version
    }
  };

  let bin = store.binary(&version);
  let mut cmd = Command::new(&bin);
  // Claude's own updater would install a second copy under ~/.local
  cmd.args(rest).env("DISABLE_AUTOUPDATER", "1");
  match exec(&mut cmd).with_context(|| format!("run {}", bin.display()))? {}
}

/// Whether claude has been installed into `<PORTOBELLO_HOME>/claude` (any channel).
pub fn is_installed() -> anyhow::Result<bool> {
  let store = Store::new("claude", "claude")?;
  Ok(!store.installed_channels()?.is_empty())
}

/// Updates every installed channel, or installs `latest` when none is. With `force`,
/// downloads again even if up to date.
pub fn update(force: bool) -> anyhow::Result<()> {
  let store = Store::new("claude", "claude")?;
  let args = update::ClaudeUpdateCommand {
    channel: None,
    force,
    check: false,
  };
  update::main(&store, &args, None)
}

/// Takes a leading `--channel <name>` or `--channel=<name>` off args. Only the
/// first argument is checked; anything later belongs to claude.
fn split_channel(args: &[OsString]) -> anyhow::Result<(Option<Channel>, &[OsString])> {
  let first = args.first().and_then(|a| a.to_str());
  let (name, rest) = match first {
    Some("--channel") => {
      let Some(name) = args.get(1) else {
        anyhow::bail!("--channel needs a value: latest or stable");
      };
      (name.to_string_lossy().into_owned(), &args[2..])
    }
    Some(arg) if arg.starts_with("--channel=") => {
      (arg["--channel=".len()..].to_owned(), &args[1..])
    }
    _ => return Ok((None, args)),
  };
  let channel = Channel::from_str(&name, false)
    .map_err(|_| anyhow::anyhow!("unknown claude channel {name:?}, expected latest or stable"))?;
  Ok((Some(channel), rest))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn split(args: &[&str]) -> anyhow::Result<(Option<Channel>, Vec<String>)> {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let (channel, rest) = split_channel(&args)?;
    let rest = rest
      .iter()
      .map(|a| a.to_string_lossy().into_owned())
      .collect();
    Ok((channel, rest))
  }

  #[test]
  fn takes_a_leading_channel() -> anyhow::Result<()> {
    assert_eq!(
      split(&["--channel", "stable", "-p", "hi"])?,
      (Some(Channel::Stable), vec!["-p".into(), "hi".into()])
    );
    assert_eq!(
      split(&["--channel=latest", "update"])?,
      (Some(Channel::Latest), vec!["update".into()])
    );
    Ok(())
  }

  #[test]
  fn leaves_other_args_for_claude() -> anyhow::Result<()> {
    assert_eq!(split(&[])?, (None, vec![]));
    assert_eq!(
      split(&["--channels", "x"])?,
      (None, vec!["--channels".into(), "x".into()])
    );
    assert_eq!(
      split(&["-p", "--channel", "stable"])?,
      (None, vec!["-p".into(), "--channel".into(), "stable".into()])
    );
    Ok(())
  }

  #[test]
  fn rejects_bad_channels() {
    assert!(split(&["--channel"]).is_err());
    assert!(split(&["--channel", "nightly"]).is_err());
    assert!(split(&["--channel="]).is_err());
  }
}
