//! `bento tui`: runs an ACP harness in a minimal readline/printline terminal.
//!
//! `--theme minimal` is the only theme (and the default). `--harness` is a command split on
//! spaces (default `pi acp`); one harness runs per terminal, in the current directory, with the
//! harness's default mode and model. Lines read from stdin are sent as prompts; the agent's
//! `agent_message_chunk` text is printed, and tool permission requests are answered on stdin
//! (`y` allows once, `a` always, anything else rejects).
//!
//! Line editing, cancel, steering, session resume/list, tool rendering, multiple harnesses and
//! other themes are not implemented. ACP is spoken through the `agent-client-protocol` SDK with
//! this command's own tokio runtime, the only async command besides `orca`.

use agent_client_protocol::AcpAgent;
use agent_client_protocol::AcpAgentConfig;
use anyhow::Context;

use super::client;

const DEFAULT_HARNESS: &str = "pi acp";

#[derive(Debug, clap::Args)]
pub struct TuiCommand {
  /// Colour theme for the interface (only "minimal", the default)
  #[arg(long, value_name = "THEME")]
  pub theme: Option<String>,

  /// A harness to run, e.g. --harness "pi acp" (default: pi acp)
  #[arg(long, value_name = "COMMAND")]
  pub harness: Vec<String>,
}

pub fn main(args: &TuiCommand) -> anyhow::Result<()> {
  validate_theme(args.theme.as_deref())?;
  let harness = harness_parts(&args.harness)?;
  let label = harness.join(" ");
  let Some((program, arguments)) = harness.split_first() else {
    anyhow::bail!("harness command is empty");
  };
  let agent =
    AcpAgent::new(AcpAgentConfig::new(program.as_str()).args(arguments.iter().map(String::as_str)));
  let runtime = tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .build()
    .context("start async runtime")?;
  runtime
    .block_on(client::connect(agent))
    .with_context(|| format!("bento tui: {label} failed"))
}

fn validate_theme(theme: Option<&str>) -> anyhow::Result<()> {
  match theme {
    None | Some("minimal") => Ok(()),
    Some(theme) => anyhow::bail!("unknown theme {theme:?}: only \"minimal\" is supported"),
  }
}

fn harness_parts(harnesses: &[String]) -> anyhow::Result<Vec<String>> {
  let command = match harnesses {
    [] => DEFAULT_HARNESS,
    [harness] => harness.as_str(),
    _ => anyhow::bail!("multiple harnesses are not supported yet"),
  };
  let parts: Vec<String> = command
    .split_ascii_whitespace()
    .map(str::to_owned)
    .collect();
  if parts.is_empty() {
    anyhow::bail!("harness command is empty");
  }
  Ok(parts)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn accepts_only_the_minimal_theme() -> anyhow::Result<()> {
    validate_theme(None)?;
    validate_theme(Some("minimal"))?;
    assert!(validate_theme(Some("dark")).is_err());
    Ok(())
  }

  #[test]
  fn splits_one_harness_on_whitespace() -> anyhow::Result<()> {
    assert_eq!(harness_parts(&[])?, ["pi", "acp"]);
    assert_eq!(harness_parts(&["  pi   acp ".to_owned()])?, ["pi", "acp"]);
    assert_eq!(harness_parts(&["pi".to_owned()])?, ["pi"]);
    assert!(harness_parts(&["   ".to_owned()]).is_err());
    assert!(harness_parts(&["pi acp".to_owned(), "other acp".to_owned()]).is_err());
    Ok(())
  }
}
