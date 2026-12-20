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

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct OrcaCommand {
  /// `serve`, `update [--force]`, `version`, or arguments for Orca's CLI
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

#[cfg(not(target_os = "linux"))]
pub fn main(args: &OrcaCommand) -> anyhow::Result<()> {
  let _ = &args.args;
  anyhow::bail!("orca is only supported on Linux")
}

#[cfg(target_os = "linux")]
const USAGE: &str = "usage: orca <command> [args...]

Commands:
  serve [--address <ip>] [--port <p>]
                      Start Orca and serve it, with its web client, on
                      http://127.0.0.1:<p> (default 6768), installing Orca first if needed.
                      Browsers are paired automatically, so put authentication in front
                      of it (e.g. nginx SSO). Other arguments go to Orca
                      (see: orca serve --help).
  update [--force]    Install the latest Orca if it is newer than the installed one.
                      --force reinstalls Orca even when it is up to date.
  version             Show the installed and latest Orca versions.
  <other> [args...]   Anything else runs Orca's CLI, e.g. orca pair devices

Orca is installed into <PORTOBELLO_HOME>/orca. Update portobello itself with
`portobello upgrade`.";

#[cfg(target_os = "linux")]
pub fn main(args: &OrcaCommand) -> anyhow::Result<()> {
  use anyhow::Context;

  use super::install::Installer;
  use super::serve::serve;
  use crate::platform::exec::exec;
  use crate::platform::home;

  let args = args.args.as_slice();
  let Some(first) = args.first() else {
    eprintln!("{USAGE}");
    std::process::exit(2);
  };
  let installer = Installer::new(home::cmd_home("orca")?);

  match first.to_str() {
    Some("-h" | "--help" | "help") => {
      println!("{USAGE}");
      return Ok(());
    }
    Some("update") => {
      let mut force = false;
      for arg in &args[1..] {
        if arg != "--force" && arg != "-f" {
          anyhow::bail!("usage: orca update [--force]");
        }
        force = true;
      }
      return installer.update(force);
    }
    Some("version" | "--version") => {
      if args.len() > 1 {
        anyhow::bail!("usage: orca version");
      }
      return installer.print_version();
    }
    _ => {}
  }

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

  if first == "serve" {
    return serve(&dir, &args[1..]);
  }
  match exec(std::process::Command::new(&cli).args(args))
    .with_context(|| format!("run {}", cli.display()))? {}
}
