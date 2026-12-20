#[derive(Debug, clap::Parser)]
#[command(name = "opencode")]
pub struct OpencodeCommand {}

pub fn main(_args: &OpencodeCommand) -> anyhow::Result<()> {
  anyhow::bail!("opencode is not implemented yet")
}
