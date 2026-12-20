use clap;

#[derive(Debug, clap::Parser)]
pub struct OrcaUpdateCommand {}

pub fn main(args: &OrcaUpdateCommand) -> anyhow::Result<()> {
  Ok(())
}
