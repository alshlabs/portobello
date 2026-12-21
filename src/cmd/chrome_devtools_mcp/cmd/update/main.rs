use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;

use crate::cmd::chrome_devtools_mcp::PACKAGE;
use crate::cmd::chrome_devtools_mcp::install;
use crate::cmd::chrome_devtools_mcp::package_dir;
use crate::platform::nodejs;

/// Update chrome-devtools-mcp: reinstall Node.js and the package from npm
#[derive(Debug, clap::Parser)]
#[command(name = "chrome-devtools-mcp update")]
pub struct ChromeDevtoolsMcpUpdateCommand {
  /// Reinstall even if the installed version is up to date
  #[arg(long, conflicts_with = "check")]
  pub force: bool,

  /// Only report whether an update is available, without installing it
  #[arg(long)]
  pub check: bool,
}

pub fn main(
  home: &Path,
  node_dir: &Path,
  envs: &[(&'static str, PathBuf)],
  args: &ChromeDevtoolsMcpUpdateCommand,
) -> anyhow::Result<()> {
  if args.check {
    let latest = latest_version(node_dir, envs)?;
    match installed_version(node_dir) {
      Ok(installed) if installed == latest => println!("{PACKAGE}: {latest} (up to date)"),
      Ok(installed) => println!(
        "{PACKAGE}: update available, {installed} → {latest} (run `chrome-devtools-mcp update` to install it)"
      ),
      Err(err) => println!("{PACKAGE}: {latest} available (installed version unreadable: {err:#})"),
    }
    return Ok(());
  }

  install_if_needed(home, node_dir, envs, args.force)
}

/// Reinstalls Node.js and the package if npm has a newer version, or always when
/// `force` is set.
pub fn install_if_needed(
  home: &Path,
  node_dir: &Path,
  envs: &[(&'static str, PathBuf)],
  force: bool,
) -> anyhow::Result<()> {
  if !force {
    let latest = latest_version(node_dir, envs)?;
    match installed_version(node_dir) {
      Ok(installed) if !newer(&latest, &installed) => {
        println!("{PACKAGE}: {installed} (up to date)");
        return Ok(());
      }
      Ok(installed) => eprintln!("Updating {PACKAGE} {installed} → {latest}"),
      Err(err) => eprintln!("Installed {PACKAGE} is unreadable ({err:#}), reinstalling {latest}"),
    }
  }
  install(node_dir, envs).with_context(|| format!("reinstall {}", home.display()))
}

/// Reads the version from the installed package's package.json.
fn installed_version(node_dir: &Path) -> anyhow::Result<String> {
  let path = package_dir(node_dir).join("package.json");
  let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
  let package: serde_json::Value =
    serde_json::from_slice(&data).with_context(|| format!("read {}", path.display()))?;
  match package.get("version").and_then(|v| v.as_str()) {
    Some(version) if !version.is_empty() => Ok(version.to_owned()),
    _ => anyhow::bail!("no version in {}", path.display()),
  }
}

/// Asks the bundled npm for the package version that `npm install` would get (its
/// "latest" tag), so it follows the same registry settings as the install.
fn latest_version(
  node_dir: &Path,
  envs: &[(&'static str, PathBuf)],
) -> anyhow::Result<String> {
  let latest = nodejs::npm_output(node_dir, envs, ["view", PACKAGE, "version"])?;
  if latest.is_empty() {
    anyhow::bail!("npm view {PACKAGE} version: no version returned");
  }
  Ok(latest)
}

/// Whether version `a` is newer than `b` by semver precedence (so 0.3.0 is newer than
/// 0.3.0-rc.2). If either doesn't parse, any difference counts as newer.
fn newer(
  a: &str,
  b: &str,
) -> bool {
  let parse = |v: &str| semver::Version::parse(v.strip_prefix('v').unwrap_or(v));
  match (parse(a), parse(b)) {
    (Ok(a), Ok(b)) => a.cmp_precedence(&b).is_gt(),
    _ => a != b,
  }
}

#[cfg(test)]
mod tests {
  use super::newer;

  #[test]
  fn newer_follows_semver_precedence() {
    assert!(newer("0.3.0", "0.2.9"));
    assert!(newer("0.3.0", "0.3.0-rc.2"));
    assert!(newer("0.3.0-rc.10", "0.3.0-rc.2"));
    assert!(newer("v1.0.0", "0.9.0"));
    assert!(!newer("0.3.0", "0.3.0"));
    assert!(!newer("0.3.0+build.1", "0.3.0"));
    assert!(!newer("0.2.0", "0.3.0"));
    assert!(newer("garbage", "0.3.0"));
    assert!(!newer("garbage", "garbage"));
  }
}
