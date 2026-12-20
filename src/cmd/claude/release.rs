//! Finding claude releases on Anthropic's download server.

use std::collections::HashMap;

use anyhow::Context;
use serde::Deserialize;

use super::channel::Channel;
use crate::platform::binstore;
use crate::platform::binstore::Format;
use crate::platform::binstore::Release;
use crate::platform::http;
use crate::platform::target;

const BASE_URL: &str = "https://downloads.claude.ai/claude-code-releases";

#[derive(Debug, Deserialize)]
struct Manifest {
  version: String,
  platforms: HashMap<String, PlatformEntry>,
}

#[derive(Debug, Deserialize)]
struct PlatformEntry {
  binary: Option<String>,
  checksum: String,
  size: Option<u64>,
}

/// Looks up the version channel points to and its download for this platform.
pub fn fetch(channel: Channel) -> anyhow::Result<Release> {
  let platform = platform(target::os(), target::arch(), target::is_musl())?;

  let url = format!("{BASE_URL}/{channel}");
  let version = http::get(&url)?
    .text()
    .with_context(|| format!("read {url}"))?
    .trim()
    .to_owned();
  binstore::validate_version(&version).with_context(|| format!("from {url}"))?;

  let url = format!("{BASE_URL}/{version}/manifest.json");
  let manifest: Manifest =
    serde_json::from_reader(http::get(&url)?).with_context(|| format!("parse {url}"))?;
  release_from_manifest(&manifest, &version, platform)
}

fn release_from_manifest(
  manifest: &Manifest,
  version: &str,
  platform: &str,
) -> anyhow::Result<Release> {
  if manifest.version != version {
    anyhow::bail!(
      "claude manifest for {version} describes version {}",
      manifest.version
    );
  }
  let Some(entry) = manifest.platforms.get(platform) else {
    anyhow::bail!("claude {version} has no build for this platform ({platform})");
  };

  let default_binary = if platform.starts_with("win32") {
    "claude.exe"
  } else {
    "claude"
  };
  let binary = entry.binary.as_deref().unwrap_or(default_binary);
  if binary.is_empty() || binary.contains(['/', '\\', '?', '#']) || binary.starts_with('.') {
    anyhow::bail!("claude manifest has an invalid binary name {binary:?}");
  }

  Ok(Release {
    version: version.to_owned(),
    url: format!("{BASE_URL}/{version}/{platform}/{binary}"),
    sha256: entry.checksum.clone(),
    size: entry.size,
    format: Format::Raw,
  })
}

/// Anthropic's name for a platform, e.g. `linux-x64-musl`.
fn platform(
  os: &str,
  arch: &str,
  musl: bool,
) -> anyhow::Result<&'static str> {
  Ok(match (os, arch, musl) {
    ("linux", "x86_64", false) => "linux-x64",
    ("linux", "x86_64", true) => "linux-x64-musl",
    ("linux", "aarch64", false) => "linux-arm64",
    ("linux", "aarch64", true) => "linux-arm64-musl",
    ("macos", "x86_64", _) => "darwin-x64",
    ("macos", "aarch64", _) => "darwin-arm64",
    ("windows", "x86_64", _) => "win32-x64",
    ("windows", "aarch64", _) => "win32-arm64",
    _ => anyhow::bail!("claude is not available for {os} {arch}"),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  const MANIFEST: &str = r#"{
    "version": "2.1.353",
    "manifestSignatureEnforcement": "flag",
    "platforms": {
      "linux-x64": { "binary": "claude", "checksum": "abc", "size": 10 },
      "win32-x64": { "binary": "claude.exe", "checksum": "def", "size": 20 },
      "darwin-arm64": { "checksum": "123" }
    }
  }"#;

  fn manifest() -> anyhow::Result<Manifest> {
    Ok(serde_json::from_str(MANIFEST)?)
  }

  #[test]
  fn maps_platforms() -> anyhow::Result<()> {
    assert_eq!(platform("linux", "x86_64", false)?, "linux-x64");
    assert_eq!(platform("linux", "aarch64", true)?, "linux-arm64-musl");
    assert_eq!(platform("macos", "aarch64", false)?, "darwin-arm64");
    assert_eq!(platform("windows", "x86_64", false)?, "win32-x64");
    assert!(platform("freebsd", "x86_64", false).is_err());
    assert!(platform("linux", "riscv64", false).is_err());
    Ok(())
  }

  #[test]
  fn builds_a_release_from_the_manifest() -> anyhow::Result<()> {
    let release = release_from_manifest(&manifest()?, "2.1.353", "win32-x64")?;
    assert_eq!(
      release,
      Release {
        version: "2.1.353".to_owned(),
        url: format!("{BASE_URL}/2.1.353/win32-x64/claude.exe"),
        sha256: "def".to_owned(),
        size: Some(20),
        format: Format::Raw,
      }
    );

    // The binary name falls back to the platform default
    let release = release_from_manifest(&manifest()?, "2.1.353", "darwin-arm64")?;
    assert_eq!(
      release.url,
      format!("{BASE_URL}/2.1.353/darwin-arm64/claude")
    );
    assert_eq!(release.size, None);
    Ok(())
  }

  #[test]
  fn rejects_mismatched_or_missing_entries() -> anyhow::Result<()> {
    assert!(release_from_manifest(&manifest()?, "2.1.352", "linux-x64").is_err());
    assert!(release_from_manifest(&manifest()?, "2.1.353", "linux-arm64").is_err());
    Ok(())
  }
}
