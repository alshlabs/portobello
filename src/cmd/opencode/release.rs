//! Finds opencode releases on GitHub.
//!
//! The repo also publishes unrelated releases (`process-daemon-v0.6.1`,
//! `cli-rs-v0.1.0-preview.*`), so `releases/latest` can't be trusted: the
//! newest stable `vX.Y.Z` tag in the release list is used instead.

use anyhow::Context;
use serde::Deserialize;

use crate::platform::binstore::Format;
use crate::platform::binstore::Release;
use crate::platform::http;
use crate::platform::target;

const REPO: &str = "anomalyco/opencode";

#[derive(Debug, Deserialize)]
struct GithubRelease {
  tag_name: String,
  draft: bool,
  prerelease: bool,
}

/// The newest stable opencode release for this platform.
pub fn fetch() -> anyhow::Result<Release> {
  let (asset, format) = asset(
    target::os(),
    target::arch(),
    target::has_avx2(),
    target::is_musl(),
  )?;

  let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
  let releases: Vec<GithubRelease> =
    serde_json::from_reader(github_get(&url)?).with_context(|| format!("parse {url}"))?;
  let version = latest_version(&releases)?;

  let base = format!("https://github.com/{REPO}/releases/download/v{version}");
  let sums_url = format!("{base}/SHA256SUMS");
  let sums = github_get(&sums_url)?
    .text()
    .with_context(|| format!("read {sums_url}"))?;
  let sha256 = checksum(&sums, &asset).with_context(|| format!("in {sums_url}"))?;

  Ok(Release {
    version,
    url: format!("{base}/{asset}"),
    sha256,
    size: None,
    format,
  })
}

/// GETs a GitHub URL, explaining the unauthenticated rate limit if that's
/// what went wrong.
fn github_get(url: &str) -> anyhow::Result<reqwest::blocking::Response> {
  http::get(url).map_err(|err| {
    let status = err
      .downcast_ref::<reqwest::Error>()
      .and_then(reqwest::Error::status);
    if matches!(status.map(|s| s.as_u16()), Some(403 | 429)) {
      err.context(
        "GitHub refused the request, probably its rate limit of 60 requests an hour; try again later",
      )
    } else {
      err
    }
  })
}

/// The highest `vX.Y.Z` tag that's published and not a prerelease, without the `v`.
fn latest_version(releases: &[GithubRelease]) -> anyhow::Result<String> {
  releases
    .iter()
    .filter(|r| !r.draft && !r.prerelease)
    .filter_map(|r| stable_version(&r.tag_name))
    .max()
    .map(|v| v.to_string())
    .with_context(|| format!("no stable opencode release found on github.com/{REPO}"))
}

/// Parses a tag of exactly the form `vX.Y.Z`.
fn stable_version(tag: &str) -> Option<semver::Version> {
  let version = tag.strip_prefix('v')?;
  if !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
    return None;
  }
  semver::Version::parse(version).ok()
}

/// The hash for asset in a `SHA256SUMS` file of `<sha256>  <name>` lines.
fn checksum(
  sums: &str,
  asset: &str,
) -> anyhow::Result<String> {
  sums
    .lines()
    .filter_map(|line| line.split_once(char::is_whitespace))
    .find(|(_, name)| name.trim().trim_start_matches('*') == asset)
    .map(|(sha256, _)| sha256.to_owned())
    .with_context(|| format!("no checksum for {asset}"))
}

/// The release asset for a platform, e.g. `opencode-linux-x64-baseline-musl.tar.gz`.
fn asset(
  os: &str,
  arch: &str,
  avx2: bool,
  musl: bool,
) -> anyhow::Result<(String, Format)> {
  let (os_name, ext, format) = match os {
    "linux" => ("linux", "tar.gz", Format::TarGz),
    "macos" => ("darwin", "zip", Format::Zip),
    "windows" => ("windows", "zip", Format::Zip),
    _ => anyhow::bail!("opencode doesn't publish builds for {os}"),
  };
  let arch_name = match (os, arch) {
    (_, "x86_64") => "x64",
    ("linux" | "macos" | "windows", "aarch64") => "arm64",
    _ => anyhow::bail!("opencode doesn't publish builds for {os} {arch}"),
  };
  let baseline = if arch == "x86_64" && !avx2 {
    "-baseline"
  } else {
    ""
  };
  let musl = if os == "linux" && musl { "-musl" } else { "" };
  Ok((
    format!("opencode-{os_name}-{arch_name}{baseline}{musl}.{ext}"),
    format,
  ))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn name(
    os: &str,
    arch: &str,
    avx2: bool,
    musl: bool,
  ) -> anyhow::Result<String> {
    asset(os, arch, avx2, musl).map(|(name, _)| name)
  }

  #[test]
  fn maps_every_platform_to_its_asset() -> anyhow::Result<()> {
    let cases = [
      ("linux", "x86_64", true, false, "opencode-linux-x64.tar.gz"),
      (
        "linux",
        "x86_64",
        false,
        false,
        "opencode-linux-x64-baseline.tar.gz",
      ),
      (
        "linux",
        "x86_64",
        true,
        true,
        "opencode-linux-x64-musl.tar.gz",
      ),
      (
        "linux",
        "x86_64",
        false,
        true,
        "opencode-linux-x64-baseline-musl.tar.gz",
      ),
      (
        "linux",
        "aarch64",
        false,
        false,
        "opencode-linux-arm64.tar.gz",
      ),
      (
        "linux",
        "aarch64",
        false,
        true,
        "opencode-linux-arm64-musl.tar.gz",
      ),
      ("macos", "x86_64", true, false, "opencode-darwin-x64.zip"),
      (
        "macos",
        "x86_64",
        false,
        false,
        "opencode-darwin-x64-baseline.zip",
      ),
      (
        "macos",
        "aarch64",
        false,
        false,
        "opencode-darwin-arm64.zip",
      ),
      ("windows", "x86_64", true, false, "opencode-windows-x64.zip"),
      (
        "windows",
        "x86_64",
        false,
        false,
        "opencode-windows-x64-baseline.zip",
      ),
      (
        "windows",
        "aarch64",
        false,
        false,
        "opencode-windows-arm64.zip",
      ),
    ];
    for (os, arch, avx2, musl, expected) in cases {
      assert_eq!(
        name(os, arch, avx2, musl)?,
        expected,
        "{os} {arch} avx2={avx2} musl={musl}"
      );
    }
    assert_eq!(asset("linux", "x86_64", true, false)?.1, Format::TarGz);
    assert_eq!(asset("macos", "aarch64", false, false)?.1, Format::Zip);
    assert!(name("freebsd", "x86_64", true, false).is_err());
    assert!(name("linux", "riscv64", false, false).is_err());
    Ok(())
  }

  #[test]
  fn finds_the_checksum_for_an_asset() -> anyhow::Result<()> {
    let sums = "\
bb74  opencode-darwin-arm64.zip

66c9  opencode-linux-x64-baseline.tar.gz
1234 *opencode-linux-x64.tar.gz
";
    assert_eq!(checksum(sums, "opencode-linux-x64.tar.gz")?, "1234");
    assert_eq!(checksum(sums, "opencode-darwin-arm64.zip")?, "bb74");
    assert!(checksum(sums, "opencode-windows-x64.zip").is_err());
    assert!(checksum("", "opencode-darwin-arm64.zip").is_err());
    Ok(())
  }

  #[test]
  fn picks_the_highest_stable_release() -> anyhow::Result<()> {
    let releases: Vec<GithubRelease> = serde_json::from_str(
      r#"[
        {"tag_name": "process-daemon-v9.0.0", "draft": false, "prerelease": false},
        {"tag_name": "cli-rs-v0.1.0-preview.6", "draft": false, "prerelease": true},
        {"tag_name": "v2.6.5", "draft": false, "prerelease": false},
        {"tag_name": "v2.10.0", "draft": false, "prerelease": false},
        {"tag_name": "v3.0.0", "draft": true, "prerelease": false},
        {"tag_name": "v2.11.0", "draft": false, "prerelease": true},
        {"tag_name": "v2.12.0-beta.1", "draft": false, "prerelease": false},
        {"tag_name": "2.13.0", "draft": false, "prerelease": false}
      ]"#,
    )?;
    assert_eq!(latest_version(&releases)?, "2.10.0");
    assert!(latest_version(&releases[..2]).is_err());
    Ok(())
  }
}
