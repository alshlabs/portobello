use std::fmt;

/// A claude release channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Channel {
  Latest,
  Stable,
}

/// Env var that picks the channel when `--channel` isn't given.
pub const CHANNEL_ENV: &str = "PORTOBELLO_CLAUDE_CHANNEL";

impl Channel {
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Latest => "latest",
      Self::Stable => "stable",
    }
  }

  pub fn parse(name: &str) -> anyhow::Result<Self> {
    match name {
      "latest" => Ok(Self::Latest),
      "stable" => Ok(Self::Stable),
      _ => anyhow::bail!("unknown claude channel {name:?}, expected \"latest\" or \"stable\""),
    }
  }

  /// The channel to launch: the flag, then the env var, then the saved
  /// default, then `latest`. An unreadable default file is ignored.
  pub fn resolve(
    flag: Option<Self>,
    env: Option<&str>,
    default: Option<&str>,
  ) -> anyhow::Result<Self> {
    if let Some(channel) = flag {
      return Ok(channel);
    }
    if let Some(name) = env.filter(|name| !name.is_empty()) {
      return Self::parse(name).map_err(|err| err.context(format!("from ${CHANNEL_ENV}")));
    }
    Ok(
      default
        .and_then(|name| Self::parse(name).ok())
        .unwrap_or(Self::Latest),
    )
  }
}

impl fmt::Display for Channel {
  fn fmt(
    &self,
    f: &mut fmt::Formatter<'_>,
  ) -> fmt::Result {
    f.write_str(self.as_str())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn resolves_in_priority_order() -> anyhow::Result<()> {
    let stable = Some(Channel::Stable);
    assert_eq!(
      Channel::resolve(stable, Some("latest"), Some("latest"))?,
      Channel::Stable
    );
    assert_eq!(
      Channel::resolve(None, Some("stable"), Some("latest"))?,
      Channel::Stable
    );
    assert_eq!(
      Channel::resolve(None, None, Some("stable"))?,
      Channel::Stable
    );
    assert_eq!(
      Channel::resolve(None, Some(""), Some("stable"))?,
      Channel::Stable
    );
    assert_eq!(Channel::resolve(None, None, None)?, Channel::Latest);
    Ok(())
  }

  #[test]
  fn bad_env_is_an_error_but_bad_default_is_ignored() -> anyhow::Result<()> {
    assert!(Channel::resolve(None, Some("nightly"), None).is_err());
    assert_eq!(
      Channel::resolve(None, None, Some("nightly"))?,
      Channel::Latest
    );
    Ok(())
  }
}
