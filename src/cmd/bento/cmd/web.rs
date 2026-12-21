//! `bento web`: serves the web interface.
//!
//! TODO: implement.

#[derive(Debug, clap::Args)]
pub struct WebCommand {}

pub fn main(_args: &WebCommand) -> anyhow::Result<()> {
  anyhow::bail!("bento web is not implemented yet")
}
