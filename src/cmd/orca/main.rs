//! Runs a headless [Orca](https://github.com/stablyai/orca) server on Linux, with its
//! web client, downloading and updating Orca itself as needed.
//!
//! Orca's Linux `AppImage` is extracted into `<PORTOBELLO_HOME>/orca` (see `install`).
//! `orca serve` runs it on a free loopback port, behind a reverse proxy that pairs every
//! browser automatically (see `serve`, `proxy` and `pairing`). The proxy has no
//! authentication of its own, and is meant to sit behind one (e.g. nginx with SSO).
//!
//! Orca's own data (pairings, settings) stays where Orca puts it (`~/.config/orca`, or
//! `$ORCA_USER_DATA_PATH`). The proxy's shared pairing is kept in
//! `~/.config/portobello/orca`.

use std::ffi::OsString;
use std::net::IpAddr;

#[derive(Debug, clap::Parser)]
#[command(
  name = "orca",
  arg_required_else_help = true,
  after_help = "Any other command runs Orca's CLI, e.g. `orca status` or `orca pair devices`.\n\n\
                Orca is installed into <PORTOBELLO_HOME>/orca. Update portobello and every \
                installed harness with `portobello update`."
)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct OrcaCommand {
  #[command(subcommand)]
  pub command: OrcaCommands,
}

#[derive(Debug, clap::Subcommand)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum OrcaCommands {
  /// Start Orca and serve it, with its web client (installs Orca first if needed)
  ///
  /// Starts Orca on a private loopback port and serves it, with its web client, on
  /// http://<address>:<port>. Its web client page comes with a shared pairing, so
  /// browsers need no pairing step, and anything that can reach the port gets full
  /// access to Orca: put your own authentication in front of it (e.g. nginx with SSO).
  ///
  /// Other options go to Orca's serve (shown below), except --bind, --pairing-address
  /// and --mobile-pairing: Orca stays on loopback, behind the proxy.
  Serve(ServeCommand),

  /// Install the latest Orca if it is newer than the installed one
  Update {
    /// Reinstall Orca even when it is up to date
    #[arg(short, long, conflicts_with = "check")]
    force: bool,

    /// Only report whether an update is available, without installing it
    #[arg(long)]
    check: bool,
  },

  /// Show the installed and latest Orca versions
  Version,

  /// Orca's CLI
  #[command(external_subcommand)]
  Cli(Vec<OsString>),
}

#[derive(Debug, clap::Args)]
#[command(disable_help_flag = true)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct ServeCommand {
  /// The address to listen on. 0.0.0.0 (or ::) listens on every interface, with no
  /// authentication
  #[arg(long, default_value = "127.0.0.1")]
  pub address: IpAddr,

  /// The port to listen on
  #[arg(long, default_value_t = 6768, value_parser = clap::value_parser!(u16).range(1..))]
  pub port: u16,

  /// Print help, followed by Orca's own serve options
  #[arg(short, long)]
  pub help: bool,

  /// Options for Orca's serve, or one of its subcommands (such as `service`)
  #[arg(allow_hyphen_values = true, value_name = "ORCA_ARGS")]
  pub orca_args: Vec<OsString>,
}

#[cfg(not(target_os = "linux"))]
pub fn main(_args: &OrcaCommand) -> anyhow::Result<()> {
  anyhow::bail!("orca is only supported on Linux")
}

#[cfg(target_os = "linux")]
pub fn is_installed() -> anyhow::Result<bool> {
  use crate::platform::home;

  let installer = super::install::Installer::new(home::cmd_home("orca")?);
  installer.is_installed()
}

#[cfg(not(target_os = "linux"))]
pub fn is_installed() -> anyhow::Result<bool> {
  Ok(false)
}

#[cfg(target_os = "linux")]
pub fn update(force: bool) -> anyhow::Result<()> {
  use crate::platform::home;

  let installer = super::install::Installer::new(home::cmd_home("orca")?);
  installer.update(force)
}

#[cfg(not(target_os = "linux"))]
pub fn update(_force: bool) -> anyhow::Result<()> {
  anyhow::bail!("orca is only supported on Linux")
}

#[cfg(target_os = "linux")]
pub fn main(args: &OrcaCommand) -> anyhow::Result<()> {
  use anyhow::Context;

  use super::install::Installer;
  use super::serve::serve;
  use crate::platform::exec::exec;
  use crate::platform::home;

  let installer = Installer::new(home::cmd_home("orca")?);
  let cli_args = match &args.command {
    OrcaCommands::Update { check: true, .. } | OrcaCommands::Version => {
      return installer.print_version();
    }
    OrcaCommands::Update { force, .. } => return installer.update(*force),
    OrcaCommands::Serve(_) => None,
    OrcaCommands::Cli(cli_args) => Some(cli_args),
  };

  let dir = installer.ensure_installed()?;
  // Orca's CLI runs the app's bundled Node.js without starting Chromium
  let cli = dir.join("resources").join("bin").join("orca-ide");
  for bin in [dir.join("AppRun"), cli.clone()] {
    if !bin.try_exists()? {
      anyhow::bail!(
        "the Orca install in {} is broken ({} is missing), run `orca update --force` to reinstall it",
        dir.display(),
        bin.display()
      );
    }
  }

  match (&args.command, cli_args) {
    (OrcaCommands::Serve(serve_args), _) => serve(&dir, serve_args),
    (_, cli_args) => {
      match exec(std::process::Command::new(&cli).args(cli_args.into_iter().flatten()))
        .with_context(|| format!("run {}", cli.display()))? {}
    }
  }
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use super::*;

  #[test]
  fn other_commands_go_to_orca() -> anyhow::Result<()> {
    let args = OrcaCommand::try_parse_from(["orca", "pair", "devices", "--json"])?;
    let OrcaCommands::Cli(cli) = args.command else {
      anyhow::bail!("expected Orca's CLI");
    };
    assert_eq!(cli, ["pair", "devices", "--json"]);
    Ok(())
  }

  #[test]
  fn command_is_valid() {
    use clap::CommandFactory;
    OrcaCommand::command().debug_assert();
  }
}
