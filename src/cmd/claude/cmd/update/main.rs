use clap;

#[derive(Debug, clap::Parser)]
pub struct ClaudeUpdateCommand {}

pub fn main(args: &ClaudeUpdateCommand) -> anyhow::Result<()> {
  Ok(())
}
