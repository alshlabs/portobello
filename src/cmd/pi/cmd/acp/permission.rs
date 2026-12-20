use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use serde_json::Value;
use serde_json::json;

/// Old file text above this size gets no diff.
const DIFF_LIMIT: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
  Ask,
  AcceptEdits,
  Full,
}

impl Mode {
  const ALL: [Mode; 3] = [Mode::Ask, Mode::AcceptEdits, Mode::Full];

  pub fn parse(id: &str) -> Option<Mode> {
    Self::ALL.into_iter().find(|mode| mode.id() == id)
  }

  fn id(self) -> &'static str {
    match self {
      Mode::Ask => "ask",
      Mode::AcceptEdits => "accept-edits",
      Mode::Full => "full",
    }
  }

  /// ACP `SessionModeState` with this mode current.
  pub fn state(self) -> Value {
    let modes: Vec<Value> = Self::ALL
      .into_iter()
      .map(|mode| {
        let (name, description) = match mode {
          Mode::Ask => ("Ask", "Ask before edits, commands and other tools"),
          Mode::AcceptEdits => (
            "Accept edits",
            "Edit files freely, ask before anything else",
          ),
          Mode::Full => ("Full access", "Never ask"),
        };
        json!({"id": mode.id(), "name": name, "description": description})
      })
      .collect();
    json!({"currentModeId": self.id(), "availableModes": modes})
  }
}

/// Whether a tool call may run (`Some(true)`), is rejected (`Some(false)`), or needs the
/// user (`None`). Reads and searches never ask; `always` holds "always" answers by tool name.
pub fn decide(
  mode: Mode,
  tool: &str,
  always: &HashMap<String, bool>,
) -> Option<bool> {
  let free = match mode {
    Mode::Full => true,
    Mode::AcceptEdits => matches!(tool, "read" | "grep" | "find" | "ls" | "edit" | "write"),
    Mode::Ask => matches!(tool, "read" | "grep" | "find" | "ls"),
  };
  if free {
    return Some(true);
  }
  always.get(tool).copied()
}

/// The options of a `session/request_permission`; the ids are ACP's option kinds.
pub fn options() -> Value {
  json!([
    {"optionId": "allow_once", "name": "Allow", "kind": "allow_once"},
    {"optionId": "allow_always", "name": "Always allow", "kind": "allow_always"},
    {"optionId": "reject_once", "name": "Reject", "kind": "reject_once"},
    {"optionId": "reject_always", "name": "Always reject", "kind": "reject_always"},
  ])
}

/// Reads a `session/request_permission` result as (allowed, always). Cancelled or
/// unknown answers reject.
pub fn answer(result: Option<&Value>) -> (bool, bool) {
  let option = result
    .and_then(|result| result.pointer("/outcome/optionId"))
    .and_then(Value::as_str);
  match option {
    Some("allow_once") => (true, false),
    Some("allow_always") => (true, true),
    Some("reject_always") => (false, true),
    _ => (false, false),
  }
}

/// ACP diff content for an `edit` or `write` call, built before the tool runs.
pub fn diffs(
  tool: &str,
  args: &Value,
  cwd: &Path,
) -> Vec<Value> {
  let Some(path) = args.get("path").and_then(Value::as_str) else {
    return Vec::new();
  };
  let path = cwd.join(path);
  let mut out = Vec::new();
  match tool {
    "edit" => {
      for edit in args
        .get("edits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
      {
        if let (Some(old), Some(new)) = (edit.get("oldText"), edit.get("newText")) {
          out.push(json!({"type": "diff", "path": path, "oldText": old, "newText": new}));
        }
      }
    }
    "write" => {
      if let (Some(new), Some(old)) = (args.get("content"), old_text(&path)) {
        out.push(json!({"type": "diff", "path": path, "oldText": old, "newText": new}));
      }
    }
    _ => {}
  }
  out
}

/// `Some(Null)` for a new file, `Some(text)` for a small text file, `None` when no diff
/// can be shown (too large, binary or unreadable).
fn old_text(path: &Path) -> Option<Value> {
  let file = match std::fs::File::open(path) {
    Ok(file) => file,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Value::Null),
    Err(_) => return None,
  };
  let mut bytes = Vec::new();
  file.take(DIFF_LIMIT + 1).read_to_end(&mut bytes).ok()?;
  if u64::try_from(bytes.len()).ok()? > DIFF_LIMIT || bytes.contains(&0) {
    return None;
  }
  String::from_utf8(bytes).ok().map(Value::String)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn modes_ask_for_the_right_tools() {
    let none = HashMap::new();
    for tool in ["read", "grep", "find", "ls"] {
      assert_eq!(decide(Mode::Ask, tool, &none), Some(true));
    }
    for tool in ["edit", "write", "bash", "mcp__x__y", "custom"] {
      assert_eq!(decide(Mode::Ask, tool, &none), None, "{tool}");
      assert_eq!(decide(Mode::Full, tool, &none), Some(true));
    }
    assert_eq!(decide(Mode::AcceptEdits, "edit", &none), Some(true));
    assert_eq!(decide(Mode::AcceptEdits, "bash", &none), None);
  }

  #[test]
  fn remembers_always_answers() {
    let always = HashMap::from([("bash".to_owned(), true), ("write".to_owned(), false)]);
    assert_eq!(decide(Mode::Ask, "bash", &always), Some(true));
    assert_eq!(decide(Mode::Ask, "write", &always), Some(false));
    assert_eq!(decide(Mode::AcceptEdits, "write", &always), Some(true));
    assert_eq!(
      answer(Some(
        &json!({"outcome": {"outcome": "selected", "optionId": "allow_always"}})
      )),
      (true, true)
    );
    assert_eq!(
      answer(Some(&json!({"outcome": {"outcome": "cancelled"}}))),
      (false, false)
    );
    assert_eq!(answer(None), (false, false));
  }

  #[test]
  fn parses_modes() {
    assert_eq!(Mode::parse("accept-edits"), Some(Mode::AcceptEdits));
    assert_eq!(Mode::parse("yolo"), None);
  }

  #[test]
  fn edit_diffs_come_from_the_arguments() {
    let args = json!({"path": "a.rs", "edits": [{"oldText": "x", "newText": "y"}]});
    assert_eq!(
      diffs("edit", &args, Path::new("/p")),
      [json!({"type": "diff", "path": "/p/a.rs", "oldText": "x", "newText": "y"})]
    );
  }

  #[test]
  fn write_diffs_read_the_old_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("old.txt"), "before")?;
    std::fs::write(dir.path().join("big.txt"), vec![b'a'; 1024 * 1024 + 1])?;
    std::fs::write(dir.path().join("bin"), b"a\0b")?;
    let write = |path: &str| {
      diffs(
        "write",
        &json!({"path": path, "content": "after"}),
        dir.path(),
      )
    };

    assert_eq!(write("old.txt")[0]["oldText"], "before");
    assert_eq!(write("new.txt")[0]["oldText"], Value::Null);
    assert_eq!(write("new.txt")[0]["newText"], "after");
    assert_eq!(write("big.txt"), Vec::<Value>::new());
    assert_eq!(write("bin"), Vec::<Value>::new());
    Ok(())
  }
}
