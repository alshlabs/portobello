use crate::cmd::claude::channel::Channel;
use crate::cmd::claude::release;
use crate::platform::binstore::Store;

/// Update claude: every installed channel, or just `--channel`
#[derive(Debug, clap::Parser)]
#[command(name = "claude update")]
pub struct ClaudeUpdateCommand {
  /// Only update (or install) this channel
  #[arg(long, value_enum)]
  pub(crate) channel: Option<Channel>,

  /// Download again even if the channel is up to date
  #[arg(long, conflicts_with = "check")]
  pub(crate) force: bool,

  /// Only report whether an update is available, without installing it
  #[arg(long)]
  pub(crate) check: bool,
}

/// `channel` is a `--channel` given before `update`; one after it wins.
pub fn main(
  store: &Store,
  args: &ClaudeUpdateCommand,
  channel: Option<Channel>,
) -> anyhow::Result<()> {
  let channels = if let Some(channel) = args.channel.or(channel) {
    vec![channel]
  } else {
    let installed: Vec<Channel> = store
      .installed_channels()?
      .iter()
      .filter_map(|name| Channel::parse(name).ok())
      .collect();
    if installed.is_empty() {
      vec![Channel::Latest]
    } else {
      installed
    }
  };

  let mut changed = false;
  for channel in channels {
    let release = release::fetch(channel)?;
    let version = &release.version;
    if args.check {
      match store.channel_version(channel.as_str())? {
        None => println!("{channel}: {version} available (not installed)"),
        Some(installed) if installed == *version => println!("{channel}: {version} (up to date)"),
        Some(installed) => println!(
          "{channel}: update available, {installed} → {version} (run `claude update` to install it)"
        ),
      }
      continue;
    }
    match store.install(channel.as_str(), &release, args.force)? {
      None => println!("{channel}: {version} (installed)"),
      Some(previous) if previous == *version => {
        if args.force {
          changed = true;
          println!("{channel}: {version} (reinstalled)");
        } else {
          println!("{channel}: {version} (up to date)");
        }
      }
      Some(previous) => {
        changed = true;
        println!("{channel}: {previous} → {version}");
      }
    }
  }

  if changed {
    println!("Restart any running claude sessions to use the new version.");
  }
  Ok(())
}
