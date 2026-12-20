//! Pi's saved sessions, through `sessions.mjs` (embedded with the extension), which uses pi's
//! own session code so folders, settings and file migrations match pi's.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context;
use serde_json::Value;
use serde_json::json;

use super::session;
use crate::cmd::pi::pi;
use crate::platform::nodejs;

/// Sessions per `session/list` page.
const PAGE: usize = 50;
/// A title made from the first message is cut to this many characters.
const TITLE_CHARS: usize = 80;

/// Runs a `sessions.mjs` command with pi's Node.js, in `cwd` when given, and returns its
/// output. It takes about half a second, so callers run it off the main thread.
pub fn run(
  node_dir: &Path,
  extension: &Path,
  cwd: Option<&Path>,
  args: &[OsString],
) -> anyhow::Result<Value> {
  let mut cmd = Command::new(nodejs::node_exe(node_dir));
  cmd
    .arg(extension.join("sessions.mjs"))
    .arg(pi::sdk_entry(node_dir)?)
    .args(args)
    .stdin(Stdio::null());
  if let Some(cwd) = cwd {
    cmd.current_dir(cwd);
  }
  let output = cmd.output().context("run pi's session helper")?;
  if !output.status.success() {
    anyhow::bail!(
      "pi's session helper failed ({}): {}",
      output.status,
      String::from_utf8_lossy(&output.stderr).trim()
    );
  }
  serde_json::from_slice(&output.stdout).context("read pi's session helper output")
}

/// The `session/list` offset in an editor's `cursor`: absent or empty is the start, anything
/// but a number is invalid.
pub fn cursor(params: &Value) -> Option<usize> {
  match params.get("cursor") {
    None | Some(Value::Null) => Some(0),
    Some(Value::String(cursor)) if cursor.is_empty() => Some(0),
    Some(Value::String(cursor)) => cursor.parse().ok(),
    Some(_) => None,
  }
}

/// The `session/list` result page at `cursor` from the helper's `list` output.
pub fn page(
  sessions: &Value,
  cursor: usize,
) -> Value {
  let infos: Vec<Value> = sessions
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(info)
    .collect();
  let page: Vec<&Value> = infos
    .get(cursor..)
    .unwrap_or_default()
    .iter()
    .take(PAGE)
    .collect();
  let mut result = json!({"sessions": page});
  let next = cursor.saturating_add(PAGE);
  if next < infos.len() {
    result["nextCursor"] = json!(next.to_string());
  }
  result
}

/// ACP `SessionInfo` for one listed session. Sessions without a folder (very old ones) or with
/// an id pi would not accept are left out.
fn info(session: &Value) -> Option<Value> {
  let text = |key: &str| {
    session
      .get(key)
      .and_then(Value::as_str)
      .filter(|text| !text.trim().is_empty())
  };
  let id = text("id").filter(|id| session::valid_id(id) && !session::is_child(id))?;
  let mut info = json!({"sessionId": id, "cwd": text("cwd")?});
  if let Some(name) = text("name") {
    info["title"] = json!(clean_title(name));
  } else if let Some(first) = text("firstMessage") {
    info["title"] = json!(
      clean_title(first)
        .chars()
        .take(TITLE_CHARS)
        .collect::<String>()
    );
  }
  if let Some(modified) = text("modified") {
    info["updatedAt"] = json!(modified);
  }
  Some(info)
}

/// A title on one line, with single spaces.
pub fn clean_title(title: &str) -> String {
  title.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn reads_cursors() {
    assert_eq!(cursor(&json!({})), Some(0));
    assert_eq!(cursor(&json!({"cursor": ""})), Some(0));
    assert_eq!(cursor(&json!({"cursor": "50"})), Some(50));
    assert_eq!(cursor(&json!({"cursor": "x"})), None);
    assert_eq!(cursor(&json!({"cursor": 5})), None);
  }

  #[test]
  fn pages_sessions() {
    let sessions: Vec<Value> = (0..120)
      .map(|n| json!({"id": format!("s{n}"), "cwd": "/p"}))
      .collect();
    let sessions = Value::from(sessions);
    let first = page(&sessions, 0);
    assert_eq!(first["sessions"].as_array().map(Vec::len), Some(50));
    assert_eq!(first["nextCursor"], "50");
    let last = page(&sessions, 100);
    assert_eq!(last["sessions"][0]["sessionId"], "s100");
    assert_eq!(last.get("nextCursor"), None);
    assert_eq!(page(&sessions, 500)["sessions"], json!([]));
  }

  #[test]
  fn maps_session_info() {
    let long = "a ".repeat(100);
    let sessions = json!([
      {"id": "s1", "cwd": "/p", "name": "Named", "firstMessage": "hi", "modified": "2026-12-20T09:57:36.530Z"},
      {"id": "s2", "cwd": "/p", "firstMessage": format!("  fix\n{long}")},
      {"id": "s3", "cwd": "/p", "firstMessage": " "},
      {"id": "s4", "cwd": ""},
      {"id": "../x", "cwd": "/p"},
      {"id": "s1.sub1", "cwd": "/p", "name": "child"},
    ]);
    let infos = page(&sessions, 0)["sessions"].clone();
    assert_eq!(
      infos[0],
      json!({"sessionId": "s1", "cwd": "/p", "title": "Named", "updatedAt": "2026-12-20T09:57:36.530Z"})
    );
    let title = infos[1]["title"].as_str().unwrap_or_default();
    assert!(title.starts_with("fix a a"));
    assert_eq!(title.chars().count(), TITLE_CHARS);
    assert_eq!(infos[2], json!({"sessionId": "s3", "cwd": "/p"}));
    assert_eq!(infos.as_array().map(Vec::len), Some(3));
  }
}
