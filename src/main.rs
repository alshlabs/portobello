mod cmd;
mod platform;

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
  /// Run pi with its own portable Node.js (`pi exec ...` forwards arguments to pi, `pi acp` serves editors)
  #[clap(name = "pi")]
  Pi(cmd::pi::PiCommand),

  /// Run dsh with its own portable Node.js and pnpm (all arguments are forwarded to dsh)
  #[clap(name = "dsh")]
  Dsh(cmd::dsh::DshCommand),

  /// Run a headless Orca server with its web client (Linux only; arguments go to Orca)
  #[clap(name = "orca")]
  Orca(cmd::orca::OrcaCommand),

  /// Run opencode, downloaded from its GitHub releases (all arguments are forwarded to opencode)
  #[clap(name = "opencode")]
  Opencode(cmd::opencode::OpencodeCommand),

  /// Run Claude Code, downloaded per release channel (all arguments are forwarded to claude)
  #[clap(name = "claude")]
  Claude(cmd::claude::ClaudeCommand),

  /// Run chrome-devtools-mcp
  #[clap(name = "chrome-devtools-mcp")]
  ChromeDevtoolsMcp(cmd::chrome_devtools_mcp::ChromeDevtoolsMcpCommand),

  /// Update the binary to the latest release
  #[clap(name = "upgrade", visible_aliases = ["update", "up", "u"])]
  Upgrade(cmd::upgrade::UpgradeCommand),
}

fn main() -> anyhow::Result<()> {
  // When invoked under a tool's name (e.g. via symlink/rename), skip the
  // top-level subcommand and dispatch straight to that tool's command.
  match exe_name().as_deref() {
    Some("pi") => return cmd::pi::main(&cmd::pi::PiCommand::parse()),
    Some("dsh") => return cmd::dsh::main(&cmd::dsh::DshCommand::parse()),
    Some("orca") => return cmd::orca::main(&cmd::orca::OrcaCommand::parse()),
    Some("opencode") => return cmd::opencode::main(&cmd::opencode::OpencodeCommand::parse()),
    Some("claude") => return cmd::claude::main(&cmd::claude::ClaudeCommand::parse()),
    Some("chrome-devtools-mcp") => {
      return cmd::chrome_devtools_mcp::main(
        &cmd::chrome_devtools_mcp::ChromeDevtoolsMcpCommand::parse(),
      );
    }
    _ => {}
  }

  match Command::parse().command {
    Commands::Upgrade(args) => cmd::upgrade::main(&args),
    Commands::Pi(args) => cmd::pi::main(&args),
    Commands::Dsh(args) => cmd::dsh::main(&args),
    Commands::Orca(args) => cmd::orca::main(&args),
    Commands::Opencode(args) => cmd::opencode::main(&args),
    Commands::Claude(args) => cmd::claude::main(&args),
    Commands::ChromeDevtoolsMcp(args) => cmd::chrome_devtools_mcp::main(&args),
  }
}

/// File stem of argv[0], e.g. "pi" for `/usr/bin/pi` or `pi.exe`
fn exe_name() -> Option<String> {
  let arg0 = std::env::args_os().next()?;
  let stem = std::path::Path::new(&arg0).file_stem()?;
  Some(stem.to_string_lossy().into_owned())
}
