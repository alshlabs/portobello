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

/// GETs a GitHub URL, explaining the unauthenticated rate limit if that's
/// what went wrong.
pub fn github_get(url: &str) -> anyhow::Result<Response> {
  get(url).map_err(|err| {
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
