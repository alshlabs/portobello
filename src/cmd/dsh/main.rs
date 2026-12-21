//! Runs the `DeepSeek` Harness CLI (`dsh`) with a portable Node.js and pnpm, forwarding
//! all arguments.
//!
//! Node.js, the harness and pnpm live in `<PORTOBELLO_HOME>/dsh`:
//!
//! ```text
//! <PORTOBELLO_HOME>/dsh/nodejs/bin/node                  (Windows: nodejs/node.exe)
//! <PORTOBELLO_HOME>/dsh/nodejs/lib/node_modules/@deepseek-ai/dsh   (the harness)
//! <PORTOBELLO_HOME>/dsh/nodejs/lib/node_modules/pnpm               (Windows: nodejs/node_modules/...)
//! <PORTOBELLO_HOME>/dsh/npm-cache, <PORTOBELLO_HOME>/dsh/pnpm/...
//! ```
//!
//! On first start, when `<PORTOBELLO_HOME>/dsh/nodejs` doesn't exist, everything is
//! installed there. User config (profiles, credentials) stays in `$DSH_HOME`, which dsh
//! itself defaults to `~/.dsh`.
//!
//! `dsh portable <node|npm|pnpm> ...` runs the bundled tools directly,
//! `dsh portable version` compares the installed harness with its latest release, and
//! `dsh portable update [--force]` reinstalls the latest Node.js LTS, harness and pnpm
//! (without `--force`, only when npm has a newer harness), and
//! `dsh portable update --check` is the same as `dsh portable version`. Everything else goes to the
//! harness, so `dsh update` would boot a profile named "update".
//! `portobello update` runs the same update when dsh is installed.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;

use crate::platform::exec::exec;
use crate::platform::home;
use crate::platform::nodejs;
use crate::platform::npm;

const DSH_PACKAGE: &str = "@deepseek-ai/dsh";

/// Packages installed globally into the bundled Node.js. The harness runs pnpm (from
/// PATH) to manage profile plugins, so pnpm is bundled rather than taken from the system.
const PACKAGES: [&str; 2] = [DSH_PACKAGE, "pnpm"];

/// Packages whose install scripts may run: native modules the harness needs, and pnpm,
/// which swaps in its native binary.
const ALLOW_SCRIPTS: &str = "@deepseek-ai/dsh-subprocess-local,koffi,node-pty,protobufjs,pnpm";

const USAGE: &str = "usage: dsh portable <node|npm|pnpm|version|update> [args...]";

#[derive(Debug, clap::Parser)]
#[command(disable_help_flag = true, disable_version_flag = true)]
pub struct DshCommand {
  /// Arguments forwarded to dsh, or `portable <node|npm|pnpm|version|update> [args...]`
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  args: Vec<OsString>,
}

enum Target {
  Dsh,
  Node,
  Npm,
  Pnpm,
  Version,
  Update { force: bool },
}

pub fn main(args: &DshCommand) -> anyhow::Result<()> {
  let home = home::cmd_home("dsh")?;
  let node_dir = home.join("nodejs");
  let envs = envs(&home);
  let args = args.args.as_slice();

  let target = match args.first().and_then(|a| a.to_str()) {
    Some("portable") => portable_target(args)?,
    _ => Target::Dsh,
  };

  // First start: install Node.js, the harness and pnpm, whatever the command
  let fresh_install = !node_dir
    .try_exists()
    .with_context(|| format!("check {}", node_dir.display()))?;
  if fresh_install {
    install(&home, &node_dir, &envs)?;
  }

  let node = nodejs::node_exe(&node_dir);
  let mut cmd = Command::new(&node);

  // npm and pnpm are started through their JS entry scripts, which are the same on
  // every OS (no .cmd shims on Windows)
  match target {
    Target::Version => return print_version(&node_dir, &envs),
    Target::Update { force } => {
      // a fresh install is already the latest
      if !fresh_install {
        update_at(&home, &node_dir, &envs, force)?;
      }
      return Ok(());
    }
    Target::Node => cmd.args(&args[2..]),
    Target::Npm => cmd.arg(nodejs::npm_cli(&node_dir)).args(&args[2..]),
    // pnpm's `bin` is a native binary on Linux and a JS shim elsewhere
    Target::Pnpm => cmd
      .arg(package_dir(&node_dir, "pnpm").join("bin").join("pnpm.mjs"))
      .args(&args[2..]),
    Target::Dsh => {
      let entry = npm::resolve_bin(&node_dir, DSH_PACKAGE)?;
      if !entry.try_exists()? {
        anyhow::bail!(
          "the harness is missing from {}, run `dsh portable update` or delete that folder to reinstall it",
          node_dir.display()
        );
      }
      cmd.arg(entry).args(args)
    }
  };

  // dsh starts pnpm (for `dsh plugin`) from PATH, so the bundled tools always come first
  cmd
    .env("PATH", nodejs::path_with_bin(&node_dir)?)
    .envs(envs.iter().map(|(key, value)| (key, value)));

  match exec(&mut cmd).with_context(|| format!("run {}", node.display()))? {}
}

/// Whether dsh has been installed into `<PORTOBELLO_HOME>/dsh`.
pub fn is_installed() -> anyhow::Result<bool> {
  let node_dir = home::cmd_home("dsh")?.join("nodejs");
  node_dir
    .try_exists()
    .with_context(|| format!("check {}", node_dir.display()))
}

/// Reinstalls Node.js LTS, the harness and pnpm if npm has a newer harness, or always
/// when `force` is set.
pub fn update(force: bool) -> anyhow::Result<()> {
  let home = home::cmd_home("dsh")?;
  let node_dir = home.join("nodejs");
  update_at(&home, &node_dir, &envs(&home), force)
}

/// Parses `dsh portable <tool> [args...]`.
fn portable_target(args: &[OsString]) -> anyhow::Result<Target> {
  let rest: Vec<Option<&str>> = args[2.min(args.len())..]
    .iter()
    .map(|a| a.to_str())
    .collect();

  Ok(match args.get(1).and_then(|a| a.to_str()) {
    Some("node") => Target::Node,
    Some("npm") => Target::Npm,
    Some("pnpm") => Target::Pnpm,
    Some("version") => match rest.as_slice() {
      [] => Target::Version,
      _ => anyhow::bail!("usage: dsh portable version"),
    },
    Some("update") => match rest.as_slice() {
      [] => Target::Update { force: false },
      [Some("--force")] => Target::Update { force: true },
      [Some("--check")] => Target::Version,
      _ => anyhow::bail!("usage: dsh portable update [--force | --check]"),
    },
    _ => anyhow::bail!(USAGE),
  })
}

/// Keeps npm's and pnpm's machine-wide files in `home`. pnpm 10+ only reads
/// `pnpm_config_*` (not `npm_config_*` or XDG dirs), so it's pointed there explicitly.
/// Per-profile files (`node_modules`, lockfiles) still live under `$DSH_HOME` as normal.
fn envs(home: &Path) -> Vec<(&'static str, PathBuf)> {
  let pnpm = home.join("pnpm");
  vec![
    ("npm_config_cache", home.join("npm-cache")),
    ("pnpm_config_store_dir", pnpm.join("store")),
    ("pnpm_config_cache_dir", pnpm.join("cache")),
    ("pnpm_config_state_dir", pnpm.join("state")),
    ("pnpm_config_global_dir", pnpm.join("global")),
    (
      "pnpm_config_global_bin_dir",
      pnpm.join("global").join("bin"),
    ),
  ]
}

/// Installs the latest Node.js LTS into `node_dir`, and the harness and pnpm globally
/// into that Node.js, replacing any install already there.
fn install(
  home: &Path,
  node_dir: &Path,
  envs: &nodejs::Envs,
) -> anyhow::Result<()> {
  fs::create_dir_all(home).with_context(|| format!("create {}", home.display()))?;
  let allow_scripts = format!("--allow-scripts={ALLOW_SCRIPTS}");
  nodejs::install(node_dir, |staging| {
    nodejs::npm(
      staging,
      envs,
      ["install", "-g", allow_scripts.as_str()]
        .into_iter()
        .chain(PACKAGES),
    )
  })
}

/// Reinstalls everything when npm has a newer harness than the installed one, or
/// always when `force` is set. A harness that can't be read counts as out of date,
/// so a broken install gets repaired.
fn update_at(
  home: &Path,
  node_dir: &Path,
  envs: &nodejs::Envs,
  force: bool,
) -> anyhow::Result<()> {
  if !force {
    let latest = latest_version(node_dir, envs)?;
    match installed_version(node_dir) {
      Ok(installed) if !newer(&latest, &installed) => {
        eprintln!("dsh {installed} is up to date (use --force to reinstall anyway)");
        return Ok(());
      }
      Ok(installed) => eprintln!("Updating dsh {installed} -> {latest}"),
      Err(err) => eprintln!("Installed dsh is unreadable ({err:#}), reinstalling {latest}"),
    }
  }
  install(home, node_dir, envs)
}

/// Prints the installed harness version and its latest release on npm.
fn print_version(
  node_dir: &Path,
  envs: &nodejs::Envs,
) -> anyhow::Result<()> {
  let installed = installed_version(node_dir)?;
  let latest = latest_version(node_dir, envs)?;

  println!("dsh {installed:<12} latest {latest}");
  if newer(&latest, &installed) {
    println!("An update is available, run `dsh portable update` to install it.");
  } else {
    println!("Up to date.");
  }
  Ok(())
}

/// The harness package inside the global `node_modules` of `node_dir`.
fn package_dir(
  node_dir: &Path,
  name: &str,
) -> PathBuf {
  let mut dir = nodejs::modules_dir(node_dir);
  dir.extend(name.split('/'));
  dir
}

/// Reads the version from the installed harness's package.json.
fn installed_version(node_dir: &Path) -> anyhow::Result<String> {
  let path = package_dir(node_dir, DSH_PACKAGE).join("package.json");
  let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
  let package: serde_json::Value =
    serde_json::from_slice(&data).with_context(|| format!("read {}", path.display()))?;
  match package.get("version").and_then(|v| v.as_str()) {
    Some(version) if !version.is_empty() => Ok(version.to_owned()),
    _ => anyhow::bail!("no version in {}", path.display()),
  }
}

/// Asks the bundled npm for the harness version that `npm install` would get (its
/// "latest" tag), so it follows the same registry settings as the install.
fn latest_version(
  node_dir: &Path,
  envs: &nodejs::Envs,
) -> anyhow::Result<String> {
  let latest = nodejs::npm_output(node_dir, envs, ["view", DSH_PACKAGE, "version"])?;
  if latest.is_empty() {
    anyhow::bail!("npm view {DSH_PACKAGE} version: no version returned");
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
