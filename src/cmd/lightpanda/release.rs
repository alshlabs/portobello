//! Finds lightpanda releases on GitHub.

use anyhow::Context;
use serde::Deserialize;

use crate::platform::binstore::Format;
use crate::platform::binstore::Release;
use crate::platform::http;
use crate::platform::target;

const REPO: &str = "lightpanda-io/browser";

#[derive(Debug, Deserialize)]
struct GithubRelease {
  tag_name: String,
  assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
  name: String,
  size: u64,
  digest: Option<String>,
  browser_download_url: String,
}

/// The newest lightpanda release for this platform.
pub fn fetch() -> anyhow::Result<Release> {
  let name = asset(target::os(), target::arch())?;

  let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
  let github: GithubRelease =
    serde_json::from_reader(http::github_get(&url)?).with_context(|| format!("parse {url}"))?;
  let version = version(&github.tag_name)?;

  let Some(asset) = github.assets.into_iter().find(|a| a.name == name) else {
    anyhow::bail!("lightpanda {version} has no build for this platform ({name})");
  };
  let sha256 = parse_digest(asset.digest.as_deref())
    .with_context(|| format!("lightpanda {version} asset {name}"))?;

  Ok(Release {
    version,
    url: asset.browser_download_url,
    sha256,
    size: Some(asset.size),
    format: Format::Raw,
  })
}

/// Parses a release tag like `v1.0.10` or `1.0.10`.
fn version(tag: &str) -> anyhow::Result<String> {
  let version = tag.strip_prefix('v').unwrap_or(tag);
  semver::Version::parse(version)
    .with_context(|| format!("lightpanda release tag {tag:?} is not a version"))?;
  Ok(version.to_owned())
}

/// The sha256 hex digest from a GitHub asset digest like `sha256:<hex>`.
fn parse_digest(digest: Option<&str>) -> anyhow::Result<String> {
  let Some(digest) = digest else {
    anyhow::bail!("release asset has no sha256 digest");
  };
  let Some(hex) = digest.strip_prefix("sha256:") else {
    anyhow::bail!("unsupported release asset digest {digest:?}");
  };
  if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
    anyhow::bail!("invalid sha256 digest {digest:?}");
  }
  Ok(hex.to_ascii_lowercase())
}

/// The release asset for a platform, e.g. `lightpanda-x86_64-linux`.
fn asset(
  os: &str,
  arch: &str,
) -> anyhow::Result<String> {
  let os = match os {
    "linux" | "macos" => os,
    _ => anyhow::bail!("lightpanda doesn't publish builds for {os}"),
  };
  let arch = match arch {
    "x86_64" | "aarch64" => arch,
    _ => anyhow::bail!("lightpanda doesn't publish builds for {os} {arch}"),
  };
  Ok(format!("lightpanda-{arch}-{os}"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn maps_every_supported_platform_to_its_asset() -> anyhow::Result<()> {
    let cases = [
      ("linux", "x86_64", "lightpanda-x86_64-linux"),
      ("linux", "aarch64", "lightpanda-aarch64-linux"),
      ("macos", "x86_64", "lightpanda-x86_64-macos"),
      ("macos", "aarch64", "lightpanda-aarch64-macos"),
    ];
    for (os, arch, expected) in cases {
      assert_eq!(asset(os, arch)?, expected, "{os} {arch}");
    }
    assert!(asset("windows", "x86_64").is_err());
    assert!(asset("freebsd", "x86_64").is_err());
    assert!(asset("linux", "riscv64").is_err());
    Ok(())
  }

  #[test]
  fn normalizes_and_validates_release_tags() -> anyhow::Result<()> {
    assert_eq!(version("v1.0.10")?, "1.0.10");
    assert_eq!(version("1.0.10")?, "1.0.10");
    assert!(version("nightly").is_err());
    assert!(version("1.0").is_err());
    assert!(version("v").is_err());
    Ok(())
  }

  #[test]
  fn parses_sha256_asset_digests() -> anyhow::Result<()> {
    let hex = "a".repeat(64);
    let digest = format!("sha256:{hex}");
    assert_eq!(parse_digest(Some(&digest))?, hex);

    let upper = "A".repeat(64);
    let digest = format!("sha256:{upper}");
    assert_eq!(parse_digest(Some(&digest))?, hex);

    assert!(parse_digest(None).is_err());
    assert!(parse_digest(Some("")).is_err());
    assert!(parse_digest(Some("sha512:abcd")).is_err());
    let short = format!("sha256:{}", "a".repeat(63));
    assert!(parse_digest(Some(&short)).is_err());
    let invalid = format!("sha256:{}", "g".repeat(64));
    assert!(parse_digest(Some(&invalid)).is_err());
    Ok(())
  }
}
