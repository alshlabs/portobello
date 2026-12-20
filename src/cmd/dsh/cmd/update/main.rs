use clap;

#[derive(Debug, clap::Parser)]
pub struct DshUpdateCommand {}

pub fn main(args: &DshUpdateCommand) -> anyhow::Result<()> {
  Ok(())
}
