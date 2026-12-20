use clap;

#[derive(Debug, clap::Parser)]
pub struct PiCommand {
  #[clap(subcommand)]
  command: PiCommands,
}

#[derive(Debug, clap::Subcommand)]
enum PiCommands {
  /// Update pi to the latest release
  #[clap(name = "update")]
  Update(super::cmd::update::PiUpdateCommand),
}

pub fn main(args: &PiCommand) -> anyhow::Result<()> {
  match &args.command {
    PiCommands::Update(args) => super::cmd::update::main(args),
  }
}
