use crate::cmd::opencode::main::CHANNEL;
use crate::cmd::opencode::release;
use crate::platform::binstore::Store;

/// Update opencode to the newest stable release
#[derive(Debug, clap::Parser)]
#[command(name = "opencode update")]
pub struct OpencodeUpdateCommand {
  /// Download again even if opencode is up to date
  #[arg(long, conflicts_with = "check")]
  force: bool,

  /// Only report whether an update is available, without installing it
  #[arg(long)]
  check: bool,

  /// Accepted from `opencode upgrade <target>` only to explain that it's unsupported
  #[arg(hide = true)]
  target: Option<String>,
}

pub fn main(
  store: &Store,
  args: &OpencodeUpdateCommand,
) -> anyhow::Result<()> {
  if let Some(target) = &args.target {
    anyhow::bail!(
      "can't install opencode {target}: portobello always installs the newest stable release"
    );
  }

  let release = release::fetch()?;
  let version = &release.version;
  if args.check {
    match store.channel_version(CHANNEL)? {
      None => println!("opencode: {version} available (not installed)"),
      Some(installed) if installed == *version => println!("opencode: {version} (up to date)"),
      Some(installed) => println!(
        "opencode: update available, {installed} → {version} (run `opencode update` to install it)"
      ),
    }
    return Ok(());
  }

  let changed = match store.install(CHANNEL, &release, args.force)? {
    None => {
      println!("opencode: {version} (installed)");
      false
    }
    Some(previous) if previous == *version => {
      if args.force {
        println!("opencode: {version} (reinstalled)");
      } else {
        println!("opencode: {version} (up to date)");
      }
      args.force
    }
    Some(previous) => {
      println!("opencode: {previous} → {version}");
      true
    }
  };

  if changed {
    println!("Restart any running opencode sessions to use the new version.");
  }
  Ok(())
}
