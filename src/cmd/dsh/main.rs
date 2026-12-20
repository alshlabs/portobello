use clap;

#[derive(Debug, clap::Parser)]
pub struct DshCommand {
  #[clap(subcommand)]
  command: DshCommands,
}

#[derive(Debug, clap::Subcommand)]
enum DshCommands {
  /// Update dsh to the latest release
  #[clap(name = "update")]
  Update(super::cmd::update::DshUpdateCommand),
}

pub fn main(args: &DshCommand) -> anyhow::Result<()> {
  match &args.command {
    DshCommands::Update(args) => super::cmd::update::main(args),
  }
}
