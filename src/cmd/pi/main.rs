//! Runs the Pi CLI with a portable Node.js.
//!
//! Node.js and Pi live in `<PORTOBELLO_HOME>/pi`:
//!
//! ```text
//! <PORTOBELLO_HOME>/pi/nodejs/bin/node   (Windows: nodejs/node.exe)
//! <PORTOBELLO_HOME>/pi/nodejs/lib/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js
//!                                        (Windows: nodejs/node_modules/...)
//! <PORTOBELLO_HOME>/pi/acp/extension-<hash>/   the pi extension `pi acp` loads
//! ```
//!
//! On first start, when `<PORTOBELLO_HOME>/pi/nodejs` doesn't exist, Node.js and Pi are
//! installed there, whatever the command.
//!
//! - `pi` starts pi's interactive TUI.
//! - `pi exec [args...]` runs pi with every argument forwarded (prompts and pi's own flags).
//! - `pi node ...` and `pi npm ...` run that Node.js and npm.
//! - `pi update [args...]` runs pi's own `pi update` with the bundled node/npm.
//! - `pi acp` is an ACP agent over stdio, for editors.
//!
//! Pi's own update check is turned off on every launch (`PI_SKIP_VERSION_CHECK=1`).
//! `portobello update` runs `pi update` when pi is installed.

use clap::Subcommand;

use super::cmd::acp;
use super::cmd::exec;
use super::cmd::node;
use super::cmd::npm;
use super::cmd::update;

#[derive(Debug, clap::Parser)]
#[command(disable_version_flag = true)]
pub struct PiCommand {
  #[command(subcommand)]
  command: Option<PiSubcommand>,
}

#[derive(Debug, Subcommand)]
enum PiSubcommand {
  /// Run pi with every argument forwarded, e.g. `pi exec --continue` or `pi exec -p "task"`
  Exec(exec::PiExecCommand),
  /// Run pi's bundled node
  Node(node::PiNodeCommand),
  /// Run pi's bundled npm
  Npm(npm::PiNpmCommand),
  /// Run pi's own `pi update` with the bundled node/npm, every argument forwarded
  Update(update::PiUpdateCommand),
  /// Run an ACP (Agent Client Protocol) agent over stdio, for editors such as Zed
  Acp(acp::PiAcpCommand),
}

pub fn main(args: &PiCommand) -> anyhow::Result<()> {
  match &args.command {
    None => exec::main(&exec::PiExecCommand::default()),
    Some(PiSubcommand::Exec(args)) => exec::main(args),
    Some(PiSubcommand::Node(args)) => node::main(args),
    Some(PiSubcommand::Npm(args)) => npm::main(args),
    Some(PiSubcommand::Update(args)) => update::main(args),
    Some(PiSubcommand::Acp(args)) => acp::main(args),
  }
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use super::*;

  fn parse(args: &[&str]) -> anyhow::Result<String> {
    let args = PiCommand::try_parse_from(std::iter::once("pi").chain(args.iter().copied()))?;
    Ok(format!("{:?}", args.command))
  }

  #[test]
  fn bare_pi_has_no_subcommand() -> anyhow::Result<()> {
    assert_eq!(parse(&[])?, "None");
    Ok(())
  }

  #[test]
  fn exec_and_update_forward_everything() -> anyhow::Result<()> {
    let exec = parse(&["exec", "--help", "-p", "hi", "--continue"])?;
    assert!(
      exec.contains(r#"["--help", "-p", "hi", "--continue"]"#),
      "{exec}"
    );
    let update = parse(&["update", "--force", "--help"])?;
    assert!(update.contains(r#"["--force", "--help"]"#), "{update}");
    Ok(())
  }

  #[test]
  fn prompts_need_exec() {
    assert!(parse(&["fix the tests"]).is_err());
    assert!(parse(&["--continue"]).is_err());
  }
}
