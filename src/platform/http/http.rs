use anyhow::Context;
use reqwest::blocking::Client;
use reqwest::blocking::Response;

/// GETs url, failing on any non-success status.
///
/// There is no overall timeout, so large downloads on slow connections can finish.
pub fn get(url: &str) -> anyhow::Result<Response> {
  let client = Client::builder()
    .user_agent(concat!("portobello/", env!("CARGO_PKG_VERSION")))
    .timeout(None)
    .build()?;
  client
    .get(url)
    .send()
    .and_then(Response::error_for_status)
    .with_context(|| format!("GET {url}"))
}
