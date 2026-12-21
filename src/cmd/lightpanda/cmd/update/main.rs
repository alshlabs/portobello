use crate::cmd::lightpanda::main::CHANNEL;
use crate::cmd::lightpanda::release;
use crate::platform::binstore::Store;

/// Update lightpanda to the newest release
#[derive(Debug, clap::Parser)]
#[command(name = "lightpanda update")]
pub struct LightpandaUpdateCommand {
  /// Download again even if lightpanda is up to date
  #[arg(long, conflicts_with = "check")]
  pub(crate) force: bool,

  /// Only report whether an update is available, without installing it
  #[arg(long)]
  pub(crate) check: bool,

  /// Accepted from `lightpanda upgrade <target>` only to explain that it's unsupported
  #[arg(hide = true)]
  pub(crate) target: Option<String>,
}

pub fn main(
  store: &Store,
  args: &LightpandaUpdateCommand,
) -> anyhow::Result<()> {
  if let Some(target) = &args.target {
    anyhow::bail!(
      "can't install lightpanda {target}: portobello always installs the newest release"
    );
  }

  let release = release::fetch()?;
  let version = &release.version;
  if args.check {
    match store.channel_version(CHANNEL)? {
      None => println!("lightpanda: {version} available (not installed)"),
      Some(installed) if installed == *version => println!("lightpanda: {version} (up to date)"),
      Some(installed) => println!(
        "lightpanda: update available, {installed} → {version} (run `lightpanda update` to install it)"
      ),
    }
    return Ok(());
  }

  let changed = match store.install(CHANNEL, &release, args.force)? {
    None => {
      println!("lightpanda: {version} (installed)");
      false
    }
    Some(previous) if previous == *version => {
      if args.force {
        println!("lightpanda: {version} (reinstalled)");
      } else {
        println!("lightpanda: {version} (up to date)");
      }
      args.force
    }
    Some(previous) => {
      println!("lightpanda: {previous} → {version}");
      true
    }
  };

  if changed {
    println!("Restart running lightpanda processes to use the new version.");
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use super::LightpandaUpdateCommand;

  #[test]
  fn update_parses_force_and_check() -> anyhow::Result<()> {
    let args = LightpandaUpdateCommand::try_parse_from(["lightpanda update", "--force"])?;
    assert!(args.force);
    assert!(!args.check);

    let args = LightpandaUpdateCommand::try_parse_from(["lightpanda update", "--check"])?;
    assert!(args.check);
    assert!(!args.force);

    assert!(
      LightpandaUpdateCommand::try_parse_from(["lightpanda update", "--force", "--check"]).is_err()
    );
    Ok(())
  }
}
