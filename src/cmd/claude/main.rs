use clap;

#[derive(Debug, clap::Parser)]
pub struct ClaudeCommand {
  #[clap(subcommand)]
  command: ClaudeCommands,
}

#[derive(Debug, clap::Subcommand)]
enum ClaudeCommands {
  /// Update claude to the latest release
  #[clap(name = "update")]
  Update(super::cmd::update::ClaudeUpdateCommand),
}

pub fn main(args: &ClaudeCommand) -> anyhow::Result<()> {
  match &args.command {
    ClaudeCommands::Update(args) => super::cmd::update::main(args),
  }
}
