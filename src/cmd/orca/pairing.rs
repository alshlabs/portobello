//! How browsers are paired with Orca.
//!
//! Orca has no cookie or header to inject: a browser authenticates inside an end-to-end
//! encrypted WebSocket session, with a pairing code (endpoint, device token, Orca's
//! public key) that it reads from the page URL. So the proxy hands every browser a
//! pairing code.
//!
//! A pairing link from `orca-ide pair` is a single-use ticket: the first browser that
//! registers its own device key from it retires it, and every other browser using it is
//! refused. A client that exchanges the ticket gets a lasting device token instead, and
//! browsers that pair with that token each get their own device key without retiring
//! it. `orca-ide environment add` makes that exchange, so the proxy pairs once through
//! it, saves the result, and gives the same lasting pairing to every browser.

use std::fmt;
use std::fs;
use std::io;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::Context;
use base64::Engine;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use tokio::process::Command;

/// The lasting pairing given to browsers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
  pub device_token: String,
  pub public_key_b64: String,
  pub paired_device_id: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub host_descriptor: Option<Value>,
}

impl Credential {
  /// An `orca://pair` URL for the credential, with the given endpoint.
  pub fn pairing_url(
    &self,
    endpoint: &str,
  ) -> String {
    let mut fields = serde_json::json!({
      "v": 2,
      "endpoint": endpoint,
      "deviceToken": self.device_token,
      "publicKeyB64": self.public_key_b64,
      "pairedDeviceId": self.paired_device_id,
      "scope": "runtime",
    });
    if let (Some(descriptor), Some(fields)) = (&self.host_descriptor, fields.as_object_mut()) {
      fields.insert("hostDescriptor".to_string(), descriptor.clone());
    }
    // URL-safe, which the web client accepts, so it needs no escaping in the URL
    let code = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(fields.to_string());
    format!("orca://pair?code={code}")
  }
}

/// An error Orca's CLI reported in its JSON output.
#[derive(Debug)]
struct CliError {
  command: String,
  code: String,
  message: String,
}

impl fmt::Display for CliError {
  fn fmt(
    &self,
    f: &mut fmt::Formatter<'_>,
  ) -> fmt::Result {
    write!(
      f,
      "orca-ide {}: {} {}",
      self.command, self.code, self.message
    )
  }
}

impl std::error::Error for CliError {}

pub struct Pairer {
  /// Orca's CLI, orca-ide
  pub cli: PathBuf,
  /// Where the credential is saved, private to this user
  pub state_dir: PathBuf,
  /// Orca's own endpoint, `ws://127.0.0.1:<internal port>`
  pub endpoint: String,
}

impl Pairer {
  fn credential_file(&self) -> PathBuf {
    self.state_dir.join("pairing.json")
  }

  /// The HOME the CLI runs with when it acts as a client, so it doesn't add a saved
  /// environment to the profile Orca serves.
  fn client_home(&self) -> PathBuf {
    self.state_dir.join("client")
  }

  /// Returns a credential Orca accepts (`current`, the saved one, or a new pairing), and
  /// whether it is a new pairing. It fails while Orca isn't answering yet.
  pub async fn ensure(
    &self,
    current: Option<Credential>,
  ) -> anyhow::Result<(Credential, bool)> {
    if let Some(current) = current.or_else(|| self.load())
      && self.check(&current).await?
    {
      return Ok((current, false));
    }
    let credential = self.pair().await?;
    if let Err(err) = self.save(&credential) {
      eprintln!("orca: saving the pairing: {err:#}");
    }
    Ok((credential, true))
  }

  /// Asks Orca for a pairing ticket and exchanges it for a lasting credential.
  async fn pair(&self) -> anyhow::Result<Credential> {
    let offer = self
      .run(false, &["pair", "--address", "127.0.0.1", "--json"])
      .await?;
    let Some(pairing_url) = offer.get("pairingUrl").and_then(Value::as_str) else {
      anyhow::bail!("orca-ide pair: no pairing link in {offer}");
    };
    let fields = decode_pairing_url(pairing_url)?;

    let env_file = self
      .client_home()
      .join(".config")
      .join("orca")
      .join("orca-environments.json");
    let _ = fs::remove_file(&env_file);
    let credential = self.exchange(pairing_url, &fields, &env_file).await;
    // The credential is saved in pairing.json only
    let _ = fs::remove_file(&env_file);
    credential
  }

  async fn exchange(
    &self,
    pairing_url: &str,
    fields: &Map<String, Value>,
    env_file: &std::path::Path,
  ) -> anyhow::Result<Credential> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Saved {
      environments: Vec<Environment>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Environment {
      paired_device_id: String,
      endpoints: Vec<Endpoint>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Endpoint {
      device_token: String,
      public_key_b64: String,
    }

    self
      .run(
        true,
        &[
          "environment",
          "add",
          "--name",
          "portobello",
          "--pairing-code",
          pairing_url,
          "--json",
        ],
      )
      .await?;
    let data = fs::read(env_file).context("orca-ide environment add saved nothing")?;
    let saved: Saved =
      serde_json::from_slice(&data).with_context(|| format!("read {}", env_file.display()))?;

    let unexpected = || anyhow::anyhow!("unexpected contents in {}", env_file.display());
    let [environment] = saved.environments.as_slice() else {
      return Err(unexpected());
    };
    let endpoint = environment.endpoints.first().ok_or_else(unexpected)?;
    let credential = Credential {
      device_token: endpoint.device_token.clone(),
      public_key_b64: endpoint.public_key_b64.clone(),
      paired_device_id: environment.paired_device_id.clone(),
      host_descriptor: fields.get("hostDescriptor").cloned(),
    };
    if credential.device_token.is_empty() || credential.public_key_b64.is_empty() {
      return Err(unexpected());
    }
    if fields.get("deviceToken").and_then(Value::as_str) == Some(&credential.device_token) {
      // Still the single-use ticket: only the first browser would get in
      anyhow::bail!(
        "this Orca version didn't exchange the pairing ticket for a lasting token, so browsers can't share a pairing"
      );
    }
    Ok(credential)
  }

  /// Connects to Orca with the credential, as a client. Returns false when Orca refuses
  /// it (revoked, or another profile).
  async fn check(
    &self,
    credential: &Credential,
  ) -> anyhow::Result<bool> {
    let pairing_url = credential.pairing_url(&self.endpoint);
    match self
      .run(true, &["status", "--pairing-code", &pairing_url, "--json"])
      .await
    {
      Ok(_) => Ok(true),
      Err(err)
        if err
          .downcast_ref::<CliError>()
          .is_some_and(|err| err.code == "unauthorized") =>
      {
        Ok(false)
      }
      Err(err) => Err(err),
    }
  }

  /// Runs Orca's CLI with --json output and returns its result. As a client, it runs
  /// with a private HOME rather than the one of the Orca it talks to.
  async fn run(
    &self,
    as_client: bool,
    args: &[&str],
  ) -> anyhow::Result<Value> {
    #[derive(Deserialize)]
    struct Response {
      ok: bool,
      #[serde(default)]
      result: Value,
      error: Option<ResponseError>,
    }
    #[derive(Deserialize)]
    struct ResponseError {
      #[serde(default)]
      code: String,
      #[serde(default)]
      message: String,
    }

    let mut cmd = Command::new(&self.cli);
    cmd
      .args(args)
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .kill_on_drop(true);
    if as_client {
      let home = self.client_home();
      fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&home)
        .with_context(|| format!("create {}", home.display()))?;
      cmd
        .env_remove("ORCA_USER_DATA_PATH")
        .env_remove("ORCA_USER_DATA")
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("HOME", home);
    }

    let mut command = args.first().copied().unwrap_or_default().to_string();
    if let Some(sub) = args.get(1).filter(|sub| !sub.starts_with('-')) {
      command = format!("{command} {sub}");
    }

    let output = tokio::time::timeout(Duration::from_mins(1), cmd.output())
      .await
      .with_context(|| format!("orca-ide {command}: timed out"))?
      .with_context(|| format!("run {}", self.cli.display()))?;

    let response: Response = serde_json::from_slice(&output.stdout).map_err(|err| {
      anyhow::anyhow!(
        "orca-ide {command}: {}: {}",
        if output.status.success() {
          err.to_string()
        } else {
          output.status.to_string()
        },
        String::from_utf8_lossy(&output.stderr).trim()
      )
    })?;
    if !response.ok {
      let (code, message) = response.error.map_or_else(
        || ("error".to_string(), String::new()),
        |e| (e.code, e.message),
      );
      return Err(
        CliError {
          command,
          code,
          message,
        }
        .into(),
      );
    }
    Ok(response.result)
  }

  fn load(&self) -> Option<Credential> {
    let data = fs::read(self.credential_file()).ok()?;
    let credential: Credential = serde_json::from_slice(&data).ok()?;
    (!credential.device_token.is_empty() && !credential.public_key_b64.is_empty())
      .then_some(credential)
  }

  fn save(
    &self,
    credential: &Credential,
  ) -> anyhow::Result<()> {
    fs::DirBuilder::new()
      .recursive(true)
      .mode(0o700)
      .create(&self.state_dir)?;
    let data = serde_json::to_vec_pretty(credential)?;
    let file = self.credential_file();
    let tmp = file.with_extension("json.new");
    let mut out = fs::OpenOptions::new()
      .write(true)
      .create(true)
      .truncate(true)
      .mode(0o600)
      .open(&tmp)?;
    out.write_all(&data)?;
    drop(out);
    fs::rename(&tmp, &file)?;
    Ok(())
  }
}

/// The fields of an `orca://pair?code=...` URL's code, which is base64 JSON (either
/// alphabet, padding optional, like the web client accepts).
fn decode_pairing_url(pairing_url: &str) -> anyhow::Result<Map<String, Value>> {
  let query = pairing_url
    .strip_prefix("orca://pair")
    .filter(|rest| rest.starts_with(['?', '/']))
    .and_then(|rest| rest.split_once('?'))
    .map(|(_, query)| query.split('#').next().unwrap_or_default())
    .context("unexpected pairing link from Orca")?;
  let code = query
    .split('&')
    .filter_map(|pair| pair.split_once('='))
    .find(|(key, _)| *key == "code")
    .map(|(_, value)| percent_decode(value))
    .transpose()?
    .unwrap_or_default();

  let code = code.replace('-', "+").replace('_', "/");
  let raw = base64::engine::general_purpose::STANDARD_NO_PAD_INDIFFERENT
    .decode(code.trim_end_matches('='))
    .context("decode pairing code")?;
  serde_json::from_slice(&raw).context("decode pairing code")
}

/// Decodes %XX escapes (a + stays a +, as base64 needs).
fn percent_decode(value: &str) -> anyhow::Result<String> {
  let bytes = value.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' {
      let hex = bytes
        .get(i + 1..i + 3)
        .and_then(|hex| std::str::from_utf8(hex).ok())
        .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        .context("invalid escape in pairing link")?;
      out.push(hex);
      i += 3;
    } else {
      out.push(bytes[i]);
      i += 1;
    }
  }
  Ok(String::from_utf8(out)?)
}

/// Where per-user state is kept: `$XDG_CONFIG_HOME/portobello/orca`, or
/// `~/.config/portobello/orca`.
pub fn state_dir() -> anyhow::Result<PathBuf> {
  let config = std::env::var_os("XDG_CONFIG_HOME")
    .map(PathBuf::from)
    .filter(|dir| dir.is_absolute())
    .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))
    .context("find the config folder")?;
  Ok(config.join("portobello").join("orca"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pairing_urls_round_trip() -> anyhow::Result<()> {
    let credential = Credential {
      device_token: "token".to_string(),
      public_key_b64: "key+/==".to_string(),
      paired_device_id: "device".to_string(),
      host_descriptor: Some(serde_json::json!({"name": "host"})),
    };
    let fields = decode_pairing_url(&credential.pairing_url("wss://orca.example.com"))?;
    assert_eq!(fields["endpoint"], "wss://orca.example.com");
    assert_eq!(fields["deviceToken"], "token");
    assert_eq!(fields["publicKeyB64"], "key+/==");
    assert_eq!(fields["hostDescriptor"]["name"], "host");
    Ok(())
  }

  #[test]
  fn decodes_standard_base64_codes() -> anyhow::Result<()> {
    // {"a":"?>"} in standard base64 with padding, percent-escaped
    let fields = decode_pairing_url("orca://pair?x=1&code=eyJhIjoiPz4ifQ%3D%3D")?;
    assert_eq!(fields["a"], "?>");
    assert!(decode_pairing_url("https://pair?code=e30").is_err());
    Ok(())
  }
}
