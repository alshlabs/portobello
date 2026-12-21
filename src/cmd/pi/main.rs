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
//! - `pi [args...]` starts pi with every argument forwarded, e.g. `pi --session xxxx` or `pi -p "task"`.
//! - `pi exec [args...]` is the same, for prompts that would otherwise name a subcommand.
//! - `pi node ...` and `pi npm ...` run that Node.js and npm.
//! - `pi update [args...]` runs pi's own `pi update` with the bundled node/npm.
//! - `pi acp` is an ACP agent over stdio, for editors.
//!
//! Pi's own update check is turned off on every launch (`PI_SKIP_VERSION_CHECK=1`).
//! `portobello update` runs `pi update` when pi is installed.

use std::ffi::OsString;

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
  /// Arguments forwarded to pi
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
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
    None => exec::run(&args.args),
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

  fn parse(args: &[&str]) -> anyhow::Result<(String, Vec<String>)> {
    let args = PiCommand::try_parse_from(std::iter::once("pi").chain(args.iter().copied()))?;
    let forwarded = args
      .args
      .iter()
      .map(|arg| arg.to_string_lossy().into_owned())
      .collect();
    Ok((format!("{:?}", args.command), forwarded))
  }

  #[test]
  fn bare_pi_has_no_subcommand() -> anyhow::Result<()> {
    let (command, forwarded) = parse(&[])?;
    assert_eq!(command, "None");
    assert_eq!(forwarded, [] as [String; 0]);
    Ok(())
  }

  #[test]
  fn root_arguments_forward_to_pi() -> anyhow::Result<()> {
    for (args, expected) in [
      (vec!["--session", "xxxx"], vec!["--session", "xxxx"]),
      (vec!["--session=xxxx"], vec!["--session=xxxx"]),
      (vec!["--continue"], vec!["--continue"]),
      (vec!["fix the tests"], vec!["fix the tests"]),
      (vec!["--session", "exec"], vec!["--session", "exec"]),
    ] {
      let (command, forwarded) = parse(&args)?;
      assert_eq!(command, "None", "{args:?}");
      assert_eq!(forwarded, expected, "{args:?}");
    }
    Ok(())
  }

  #[test]
  fn exec_and_update_forward_everything() -> anyhow::Result<()> {
    let (exec, forwarded) = parse(&["exec", "--help", "-p", "hi", "--continue"])?;
    assert!(
      exec.contains(r#"["--help", "-p", "hi", "--continue"]"#),
      "{exec}"
    );
    assert_eq!(forwarded, [] as [String; 0]);
    let (update, forwarded) = parse(&["update", "--force", "--help"])?;
    assert!(update.contains(r#"["--force", "--help"]"#), "{update}");
    assert_eq!(forwarded, [] as [String; 0]);
    Ok(())
  }
}
