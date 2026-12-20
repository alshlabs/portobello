//! The reverse proxy in front of Orca. It forwards everything to Orca, including its
//! WebSocket. The one change is to Orca's web client page, which gets the shared
//! pairing, addressed to the host the browser used, so no browser has to pair by hand.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use bytes::Bytes;
use http_body_util::BodyExt;
use http_body_util::Empty;
use http_body_util::Full;
use http_body_util::Limited;
use http_body_util::combinators::BoxBody;
use hyper::Method;
use hyper::Request;
use hyper::Response;
use hyper::StatusCode;
use hyper::body::Incoming;
use hyper::header;
use hyper::header::HeaderMap;
use hyper::header::HeaderName;
use hyper::header::HeaderValue;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::net::TcpStream;

use super::pairing::Credential;
use super::pairing::Pairer;

type Body = BoxBody<Bytes, hyper::Error>;

/// The paths Orca serves its web client page on.
const WEB_CLIENT_PAGES: [&str; 2] = ["/web-index.html", "/index.html"];

/// Where Orca's web client saves its pairing in localStorage.
const WEB_CLIENT_STORAGE_KEY: &str = "orca.web.runtimeEnvironment.v1";

/// The largest web client page that gets the pairing added.
const MAX_PAGE_SIZE: usize = 8 << 20;

/// Headers that only apply to one connection, so they aren't forwarded.
const HOP_HEADERS: [&str; 9] = [
  "connection",
  "keep-alive",
  "proxy-connection",
  "proxy-authenticate",
  "proxy-authorization",
  "te",
  "trailer",
  "transfer-encoding",
  "upgrade",
];

/// Headers about the client that Orca shouldn't see. Every client reaches Orca from
/// loopback, which Orca always accepts.
const FORWARDED_HEADERS: [&str; 4] = [
  "forwarded",
  "x-forwarded-for",
  "x-forwarded-host",
  "x-forwarded-proto",
];

pub struct Proxy {
  /// Orca, on loopback
  target: SocketAddr,
  /// None until the proxy has paired with Orca
  credential: Mutex<Option<Credential>>,
}

impl Proxy {
  pub fn new(target: SocketAddr) -> Self {
    Self {
      target,
      credential: Mutex::new(None),
    }
  }

  fn credential(&self) -> Option<Credential> {
    self
      .credential
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
  }

  fn set_credential(
    &self,
    credential: Credential,
  ) {
    *self
      .credential
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(credential);
  }

  async fn handle(
    &self,
    req: Request<Incoming>,
  ) -> Response<Body> {
    // WebSockets (the web client's also connects to /) and everything else go to Orca
    let page = matches!(*req.method(), Method::GET | Method::HEAD)
      && !req.headers().contains_key(header::UPGRADE);
    let path = req.uri().path();

    if page && path == "/" {
      let mut target = "/web-index.html".to_string();
      if let Some(query) = req.uri().query() {
        target = format!("{target}?{query}");
      }
      return redirect(&target);
    }

    if page && WEB_CLIENT_PAGES.contains(&path) {
      let Some(credential) = self.credential() else {
        let mut response = text(
          StatusCode::SERVICE_UNAVAILABLE,
          "Orca is starting, reload in a moment.",
        );
        response
          .headers_mut()
          .insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
        return response;
      };
      let endpoint = browser_endpoint(&req);
      return self.forward(req, Some((credential, endpoint))).await;
    }

    self.forward(req, None).await
  }

  /// Forwards `req` to Orca. With `page` (the pairing and the browser's endpoint), the
  /// response is the web client page and gets the pairing added.
  async fn forward(
    &self,
    req: Request<Incoming>,
    page: Option<(Credential, String)>,
  ) -> Response<Body> {
    match self.try_forward(req, page).await {
      Ok(response) => response,
      Err(err) => text(
        StatusCode::BAD_GATEWAY,
        &format!("Orca isn't reachable (it may still be starting): {err:#}"),
      ),
    }
  }

  async fn try_forward(
    &self,
    mut req: Request<Incoming>,
    page: Option<(Credential, String)>,
  ) -> anyhow::Result<Response<Body>> {
    let upgrade = req.headers().get(header::UPGRADE).cloned();
    let client_upgrade = upgrade.is_some().then(|| hyper::upgrade::on(&mut req));
    let is_head = req.method() == Method::HEAD;

    let (mut parts, body) = req.into_parts();
    parts.uri = parts
      .uri
      .path_and_query()
      .map_or("/", |path| path.as_str())
      .parse()?;
    parts.version = hyper::Version::HTTP_11;
    let headers = &mut parts.headers;
    remove_hop_headers(headers);
    for name in FORWARDED_HEADERS {
      headers.remove(name);
    }
    // Orca gets its own Host
    headers.insert(
      header::HOST,
      HeaderValue::from_str(&self.target.to_string())?,
    );
    if let Some(upgrade) = upgrade {
      headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
      headers.insert(header::UPGRADE, upgrade);
    }
    if page.is_some() {
      // The page gets edited, so ask for it uncompressed
      headers.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
      );
    }

    let stream = TcpStream::connect(self.target).await?;
    let (mut sender, connection) =
      hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
      let _ = connection.with_upgrades().await;
    });
    let mut response = sender
      .send_request(Request::from_parts(parts, body))
      .await?;

    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
      let Some(client_upgrade) = client_upgrade else {
        anyhow::bail!("Orca switched protocols without being asked to");
      };
      let orca_upgrade = hyper::upgrade::on(&mut response);
      tokio::spawn(async move {
        if let (Ok(client), Ok(orca)) = tokio::join!(client_upgrade, orca_upgrade) {
          let _ =
            tokio::io::copy_bidirectional(&mut TokioIo::new(client), &mut TokioIo::new(orca)).await;
        }
      });
      return Ok(response.map(|_| empty()));
    }

    remove_hop_headers(response.headers_mut());
    match page {
      Some((credential, endpoint)) => add_pairing(response, &credential, &endpoint, is_head).await,
      None => Ok(response.map(BodyExt::boxed)),
    }
  }
}

/// Serves `proxy` on `listener`, forever.
pub async fn serve(
  listener: TcpListener,
  proxy: Arc<Proxy>,
) {
  loop {
    let stream = match listener.accept().await {
      Ok((stream, _)) => stream,
      Err(err) => {
        // Such as running out of file descriptors, which passes
        eprintln!("orca: proxy: {err}");
        tokio::time::sleep(Duration::from_millis(100)).await;
        continue;
      }
    };
    let proxy = Arc::clone(&proxy);
    tokio::spawn(async move {
      let service = service_fn(move |req| {
        let proxy = Arc::clone(&proxy);
        async move { Ok::<_, Infallible>(proxy.handle(req).await) }
      });
      let _ = hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await;
    });
  }
}

/// Pairs with Orca once it answers, then checks every few minutes that Orca still
/// accepts the pairing, and pairs again if it doesn't (e.g. after a revoke).
pub async fn maintain(
  proxy: Arc<Proxy>,
  pairer: Pairer,
  location: String,
) {
  let start = Instant::now();
  let mut last_error = String::new();
  loop {
    let mut delay = Duration::from_secs(2);
    let current = proxy.credential();
    match pairer.ensure(current.clone()).await {
      Ok((credential, new_pairing)) => {
        if new_pairing {
          eprintln!(
            "orca: paired with Orca as device {}",
            credential.paired_device_id
          );
        }
        if current.is_none() {
          eprintln!("orca: web client on {location} (pairs each browser automatically)");
        }
        proxy.set_credential(credential);
        delay = Duration::from_mins(5);
        last_error.clear();
      }
      Err(err) => {
        let err = format!("{err:#}");
        // Not while Orca is still starting, when failures are expected
        if err != last_error && (current.is_some() || start.elapsed() > Duration::from_mins(2)) {
          eprintln!("orca: pairing with Orca: {err}");
          last_error = err;
        }
      }
    }
    tokio::time::sleep(delay).await;
  }
}

/// Adds the pairing to the web client page in `response`.
async fn add_pairing(
  response: Response<Incoming>,
  credential: &Credential,
  endpoint: &str,
  is_head: bool,
) -> anyhow::Result<Response<Body>> {
  let html = response
    .headers()
    .get(header::CONTENT_TYPE)
    .and_then(|value| value.to_str().ok())
    .is_some_and(|value| value.starts_with("text/html"));
  if response.status() != StatusCode::OK
    || !html
    || response.headers().contains_key(header::CONTENT_ENCODING)
  {
    return Ok(response.map(BodyExt::boxed));
  }

  let (mut parts, body) = response.into_parts();
  // It carries a credential and depends on the host the browser used
  parts
    .headers
    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
  parts.headers.remove(header::ETAG);
  parts.headers.remove(header::LAST_MODIFIED);
  if is_head {
    parts.headers.remove(header::CONTENT_LENGTH);
    return Ok(Response::from_parts(parts, body.boxed()));
  }

  let page = Limited::new(body, MAX_PAGE_SIZE)
    .collect()
    .await
    .map_err(|err| anyhow::anyhow!("read the web client page: {err}"))?
    .to_bytes();
  let script = pairing_script(
    &credential.pairing_url(endpoint),
    &credential.public_key_b64,
  );
  let page = inject_script(&page, script.as_bytes());
  parts
    .headers
    .insert(header::CONTENT_LENGTH, page.len().into());
  Ok(Response::from_parts(parts, full(page)))
}

/// Puts the pairing in the page URL's fragment, where Orca's web client looks for one
/// when it starts. The client saves it, removes it from the URL and registers a device
/// key of its own. The fragment never reaches a server.
///
/// It does nothing when the URL already has a pairing, or the browser already saved one
/// for this Orca (same public key): offered a pairing again, the client would register
/// yet another device key on every page load.
fn pairing_script(
  pairing_url: &str,
  public_key_b64: &str,
) -> String {
  let url = js_string(pairing_url);
  let key = js_string(public_key_b64);
  let storage = js_string(WEB_CLIENT_STORAGE_KEY);
  format!(
    concat!(
      r#"<script>(function(){{try{{var l=location,q=new URLSearchParams(l.search);"#,
      r#"if(l.hash.length>1||["pairing","pair","code","token"].some(function(k){{return q.get(k)}}))return;"#,
      r#"try{{var s=JSON.parse(localStorage.getItem({storage})||"null");"#,
      r#"if(s&&Array.isArray(s.endpoints)&&s.endpoints.some(function(e){{return e&&e.publicKeyB64==={key}}}))return}}catch(e){{}}"#,
      r##"history.replaceState(history.state,"",l.pathname+l.search+"#pairing="+encodeURIComponent({url}))"##,
      r#"}}catch(e){{}}}})()</script>"#,
    ),
    storage = storage,
    key = key,
    url = url,
  )
}

/// A JSON string literal that is also safe inside an HTML `<script>`.
fn js_string(value: &str) -> String {
  Value::String(value.to_string())
    .to_string()
    .replace('<', "\\u003c")
    .replace('>', "\\u003e")
    .replace('&', "\\u0026")
}

/// Inserts `script` at the start of the page's `<head>`, so it runs before the web
/// client's (deferred) module scripts.
fn inject_script(
  page: &[u8],
  script: &[u8],
) -> Bytes {
  let lower = page.to_ascii_lowercase();
  let at = find(&lower, b"<head>")
    .map(|i| i + b"<head>".len())
    .or_else(|| find(&lower, b"<script"))
    .unwrap_or(0);
  let mut out = Vec::with_capacity(page.len() + script.len());
  out.extend_from_slice(&page[..at]);
  out.extend_from_slice(script);
  out.extend_from_slice(&page[at..]);
  out.into()
}

fn find(
  haystack: &[u8],
  needle: &[u8],
) -> Option<usize> {
  haystack
    .windows(needle.len())
    .position(|window| window == needle)
}

/// The WebSocket address of this proxy as the browser sees it. The forwarded headers
/// come from a reverse proxy in front of it, such as nginx.
fn browser_endpoint<B>(req: &Request<B>) -> String {
  let first = |name: HeaderName| {
    req
      .headers()
      .get(name)
      .and_then(|value| value.to_str().ok())
      .and_then(|value| value.split(',').next())
      .map(str::trim)
      .filter(|value| !value.is_empty())
      .map(str::to_string)
  };
  let host = first(HeaderName::from_static("x-forwarded-host"))
    .or_else(|| first(header::HOST))
    .or_else(|| req.uri().authority().map(ToString::to_string))
    .unwrap_or_default();
  let https = first(HeaderName::from_static("x-forwarded-proto"))
    .is_some_and(|proto| proto.eq_ignore_ascii_case("https"));
  format!("{}://{host}", if https { "wss" } else { "ws" })
}

/// Removes the hop-by-hop headers, including any that Connection names.
fn remove_hop_headers(headers: &mut HeaderMap) {
  let named: Vec<String> = headers
    .get_all(header::CONNECTION)
    .iter()
    .filter_map(|value| value.to_str().ok())
    .flat_map(|value| value.split(','))
    .map(|name| name.trim().to_ascii_lowercase())
    .filter(|name| !name.is_empty())
    .collect();
  for name in &named {
    headers.remove(name.as_str());
  }
  for name in HOP_HEADERS {
    headers.remove(name);
  }
}

fn redirect(target: &str) -> Response<Body> {
  let mut response = text(StatusCode::FOUND, "Found");
  if let Ok(location) = HeaderValue::from_str(target) {
    response.headers_mut().insert(header::LOCATION, location);
  }
  response
}

fn text(
  status: StatusCode,
  message: &str,
) -> Response<Body> {
  let mut response = Response::new(full(format!("{message}\n")));
  *response.status_mut() = status;
  response.headers_mut().insert(
    header::CONTENT_TYPE,
    HeaderValue::from_static("text/plain; charset=utf-8"),
  );
  response
}

fn full(body: impl Into<Bytes>) -> Body {
  Full::new(body.into())
    .map_err(|never| match never {})
    .boxed()
}

fn empty() -> Body {
  Empty::new().map_err(|never| match never {}).boxed()
}

/// Gives the proxy's listener address to the startup message.
pub fn location(address: SocketAddr) -> String {
  if address.ip().is_unspecified() {
    let port = address.port();
    return format!("port {port} of every address of this machine, e.g. http://127.0.0.1:{port}");
  }
  format!("http://{address}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn injects_at_the_start_of_head() {
    let page = inject_script(b"<html><HEAD><title>x</title></head></html>", b"<s>");
    assert_eq!(&page[..], b"<html><HEAD><s><title>x</title></head></html>");
    let page = inject_script(b"<p><script src=a></script>", b"<s>");
    assert_eq!(&page[..], b"<p><s><script src=a></script>");
    assert_eq!(&inject_script(b"plain", b"<s>")[..], b"<s>plain");
  }

  #[test]
  fn escapes_script_strings() {
    assert_eq!(js_string("</script>&"), r#""\u003c/script\u003e\u0026""#);
    let script = pairing_script("orca://pair?code=abc", "key");
    assert!(script.contains(r#"encodeURIComponent("orca://pair?code=abc")"#));
    assert!(script.contains(r#"e.publicKeyB64==="key""#));
    assert_eq!(script.matches("<script>").count(), 1);
  }

  #[test]
  fn browser_endpoint_follows_forwarded_headers() -> anyhow::Result<()> {
    let req = Request::builder()
      .header("host", "127.0.0.1:6768")
      .body(())?;
    assert_eq!(browser_endpoint(&req), "ws://127.0.0.1:6768");
    let req = Request::builder()
      .header("host", "127.0.0.1:6768")
      .header("x-forwarded-host", "orca.example.com, other")
      .header("x-forwarded-proto", "HTTPS")
      .body(())?;
    assert_eq!(browser_endpoint(&req), "wss://orca.example.com");
    Ok(())
  }

  #[test]
  fn removes_hop_headers() {
    let mut headers = HeaderMap::new();
    headers.insert(
      header::CONNECTION,
      HeaderValue::from_static("keep-alive, x-secret"),
    );
    headers.insert("x-secret", HeaderValue::from_static("1"));
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
    remove_hop_headers(&mut headers);
    assert_eq!(headers.len(), 1);
    assert!(headers.contains_key(header::CONTENT_TYPE));
  }
}
