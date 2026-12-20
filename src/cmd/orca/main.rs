use clap;

#[derive(Debug, clap::Parser)]
pub struct OrcaCommand {
  #[clap(subcommand)]
  command: OrcaCommands,
}

#[derive(Debug, clap::Subcommand)]
enum OrcaCommands {
  /// Update orca to the latest release
  #[clap(name = "update")]
  Update(super::cmd::update::OrcaUpdateCommand),
}

pub fn main(args: &OrcaCommand) -> anyhow::Result<()> {
  match &args.command {
    OrcaCommands::Update(args) => super::cmd::update::main(args),
  }
}
