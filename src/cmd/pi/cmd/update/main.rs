use clap;

#[derive(Debug, clap::Parser)]
pub struct PiUpdateCommand {}

pub fn main(args: &PiUpdateCommand) -> anyhow::Result<()> {
  Ok(())
}
