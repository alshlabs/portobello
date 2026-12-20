mod cmd;

use clap::Parser;
use clap::Subcommand;

#[derive(Debug, Parser)]
#[command(version)]
struct Command {
  #[clap(subcommand)]
  command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
  /// Update the binary to the latest release
  #[clap(name = "pi")]
  Pi(cmd::pi::PiCommand),

  /// Update the binary to the latest release
  #[clap(name = "upgrade", visible_aliases = ["up", "u"])]
  Upgrade(cmd::upgrade::UpgradeCommand),
}

fn main() -> anyhow::Result<()> {
  // When invoked as `pi` (e.g. via symlink/rename), skip the top-level
  // subcommand and dispatch straight to the pi command.
  match exe_name().as_deref() {
    Some("pi") => return cmd::pi::main(&cmd::pi::PiCommand::parse()),
    _ => {}
  }

  match Command::parse().command {
    Commands::Upgrade(args) => cmd::upgrade::main(&args),
    Commands::Pi(args) => cmd::pi::main(&args),
  }
}

/// File stem of argv[0], e.g. "pi" for `/usr/bin/pi` or `pi.exe`
fn exe_name() -> Option<String> {
  let arg0 = std::env::args_os().next()?;
  let stem = std::path::Path::new(&arg0).file_stem()?;
  Some(stem.to_string_lossy().into_owned())
}
