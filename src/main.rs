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
  /// Run pi with its own portable Node.js (`pi [args...]` forwards arguments to pi, `pi acp` serves editors)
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

  /// Run Lightpanda, downloaded from its GitHub releases (all arguments are forwarded to lightpanda)
  #[clap(name = "lightpanda")]
  Lightpanda(cmd::lightpanda::LightpandaCommand),

  /// Run chrome-devtools-mcp
  #[clap(name = "chrome-devtools-mcp")]
  ChromeDevtoolsMcp(cmd::chrome_devtools_mcp::ChromeDevtoolsMcpCommand),

  /// Run bento, a terminal interface for ACP harnesses
  #[clap(name = "bento")]
  Bento(cmd::bento::BentoCommand),

  /// Update the installed harnesses and portobello itself
  #[clap(name = "update", visible_aliases = ["upgrade", "up", "u"])]
  Update(cmd::update::UpdateCommand),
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
    Some("lightpanda") => {
      return cmd::lightpanda::main(&cmd::lightpanda::LightpandaCommand::parse());
    }
    Some("chrome-devtools-mcp") => {
      return cmd::chrome_devtools_mcp::main(
        &cmd::chrome_devtools_mcp::ChromeDevtoolsMcpCommand::parse(),
      );
    }
    Some("bento") => return cmd::bento::main(&cmd::bento::BentoCommand::parse()),
    _ => {}
  }

  match Command::parse().command {
    Commands::Update(args) => cmd::update::main(&args),
    Commands::Pi(args) => cmd::pi::main(&args),
    Commands::Dsh(args) => cmd::dsh::main(&args),
    Commands::Orca(args) => cmd::orca::main(&args),
    Commands::Opencode(args) => cmd::opencode::main(&args),
    Commands::Claude(args) => cmd::claude::main(&args),
    Commands::Lightpanda(args) => cmd::lightpanda::main(&args),
    Commands::ChromeDevtoolsMcp(args) => cmd::chrome_devtools_mcp::main(&args),
    Commands::Bento(args) => cmd::bento::main(&args),
  }
}

/// File stem of argv[0], e.g. "pi" for `/usr/bin/pi` or `pi.exe`
fn exe_name() -> Option<String> {
  let arg0 = std::env::args_os().next()?;
  let stem = std::path::Path::new(&arg0).file_stem()?;
  Some(stem.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use super::Command;
  use super::Commands;

  #[test]
  fn update_is_the_command_and_upgrade_its_alias() -> anyhow::Result<()> {
    for name in ["update", "upgrade", "up", "u"] {
      let command = Command::try_parse_from(["portobello", name, "--self"])?;
      assert!(matches!(command.command, Commands::Update(_)), "{name}");
    }
    Ok(())
  }
}
