//! `portobello update --self` replaces the portobello binary with the latest release.

use anyhow::Context;

use super::constants::TARGET_REPO;
use super::upgrade::UpgradeOptions;
use super::upgrade::UpgradeOutcome;
use super::upgrade::check_for_update;
use super::upgrade::try_upgrade;

pub fn main(
  _force: bool,
  check: bool,
) -> anyhow::Result<()> {
  let current_version = env!("CARGO_PKG_VERSION");

  let options = UpgradeOptions {
    target_repo: TARGET_REPO,
    current_version,
  };

  if check {
    if let Some(version) = check_for_update(&options).context("check for a portobello update")? {
      println!("Update available: {current_version} -> {version}");
    } else {
      println!("Already on the latest version ({current_version})");
    }
    return Ok(());
  }

  println!("Starting Self Upgrade");

  match try_upgrade(&options).context("self-update")? {
    UpgradeOutcome::Skip => {
      println!("Already on the latest version ({})", current_version);
    }
    UpgradeOutcome::Success => {
      println!("Upgrade complete");
    }
  }

  Ok(())
}
