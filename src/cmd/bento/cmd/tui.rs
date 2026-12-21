//! `bento tui`: opens the terminal interface.
//!
//! TODO: implement.

#[derive(Debug, clap::Args)]
pub struct TuiCommand {
  /// Colour theme for the interface
  #[arg(long, value_name = "THEME")]
  pub theme: Option<String>,

  /// A harness to run, e.g. --harness "pi acp" (may be repeated)
  #[arg(long, value_name = "COMMAND")]
  pub harness: Vec<String>,
}

pub fn main(args: &TuiCommand) -> anyhow::Result<()> {
  anyhow::bail!(
    "bento tui is not implemented yet (theme: {}, harnesses: {})",
    args.theme.as_deref().unwrap_or("default"),
    args.harness.join(", ")
  )
}
