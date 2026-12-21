//! Updates portobello and every installed harness.
//!
//! - `portobello update` updates every harness that has been installed into
//!   `<PORTOBELLO_HOME>` (pi, dsh, claude, opencode, lightpanda, chrome-devtools-mcp, orca), then
//!   portobello itself.
//! - `portobello update --self` updates only portobello itself.
//! - `--force` reinstalls even when a harness is already up to date.
//!
//! Harnesses that were never installed are skipped. A harness that fails to update is
//! reported and the others still run; the command exits with an error at the end.

use anyhow::Context;

use super::self_update;

#[derive(Debug, clap::Parser)]
#[command(name = "update")]
pub struct UpdateCommand {
  /// Only update portobello itself
  #[clap(long = "self")]
  pub self_only: bool,

  /// Update even when already up to date
  #[clap(long)]
  pub force: bool,

  /// Only report whether a portobello update is available
  #[clap(long, conflicts_with = "force")]
  pub check: bool,
}

struct Tool {
  name: &'static str,
  is_installed: fn() -> anyhow::Result<bool>,
  update: fn(bool) -> anyhow::Result<()>,
}

pub fn main(args: &UpdateCommand) -> anyhow::Result<()> {
  if args.self_only {
    return self_update::main(args.force, args.check);
  }

  let tools = [
    Tool {
      name: "pi",
      is_installed: crate::cmd::pi::is_installed,
      update: crate::cmd::pi::update,
    },
    Tool {
      name: "dsh",
      is_installed: crate::cmd::dsh::is_installed,
      update: crate::cmd::dsh::update,
    },
    Tool {
      name: "claude",
      is_installed: crate::cmd::claude::is_installed,
      update: crate::cmd::claude::update,
    },
    Tool {
      name: "opencode",
      is_installed: crate::cmd::opencode::is_installed,
      update: crate::cmd::opencode::update,
    },
    Tool {
      name: "lightpanda",
      is_installed: crate::cmd::lightpanda::is_installed,
      update: crate::cmd::lightpanda::update,
    },
    Tool {
      name: "chrome-devtools-mcp",
      is_installed: crate::cmd::chrome_devtools_mcp::is_installed,
      update: crate::cmd::chrome_devtools_mcp::update,
    },
    Tool {
      name: "orca",
      is_installed: crate::cmd::orca::is_installed,
      update: crate::cmd::orca::update,
    },
  ];

  let mut failures = Vec::new();
  for tool in tools {
    if !(tool.is_installed)()
      .with_context(|| format!("check whether {} is installed", tool.name))?
    {
      continue;
    }
    println!("Updating {}", tool.name);
    if let Err(err) = (tool.update)(args.force) {
      eprintln!("{}: failed to update: {err:#}", tool.name);
      failures.push(tool.name);
    }
  }

  self_update::main(args.force, args.check).context("updating portobello itself")?;

  if !failures.is_empty() {
    anyhow::bail!("failed to update: {}", failures.join(", "));
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use super::UpdateCommand;

  #[test]
  fn update_parses_self_and_force() -> anyhow::Result<()> {
    let args = UpdateCommand::try_parse_from(["update", "--self", "--force"])?;
    assert!(args.self_only);
    assert!(args.force);
    let args = UpdateCommand::try_parse_from(["update"])?;
    assert!(!args.self_only);
    assert!(!args.force);
    Ok(())
  }
}
