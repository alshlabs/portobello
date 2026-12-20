use std::collections::HashMap;
use std::ffi::OsString;
use std::hash::BuildHasher;
use std::hash::RandomState;
use std::io::BufReader;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::ChildStdin;
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use anyhow::Context;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

use super::main::Event;
use super::permission::Mode;
use super::rpc;

/// How long pi gets to shut down after its stdin closes before it is killed.
const GRACE: Duration = Duration::from_secs(3);

/// One editor session and the pi child that serves it.
pub struct Session {
  pub cwd: PathBuf,
  /// The editor's additional folders; pi's tools reach any path, these only steer the model
  /// and `accept-edits`.
  pub directories: Vec<PathBuf>,
  /// `PB_ACP_CONFIG` for the extension: the editor's MCP servers in pi's shape, the
  /// additional folders and whether subagents are enabled.
  pub config: Value,
  /// The session file a new fork copies, used by its first spawn only.
  pub fork_from: Option<String>,
  /// The parent session id of a subagent child.
  pub parent: Option<String>,
  /// The `--name` of a new child, used by its first spawn only.
  pub name: Option<String>,
  /// The next child number for `<id>.sub<n>`.
  pub next_child: u32,
  /// The subagent work this child is doing for its parent.
  pub work: Option<Work>,
  pub mode: Mode,
  pub pi: Option<Pi>,
  /// Tells this pi's events apart from those of an earlier one, of this or a closed
  /// session with the same id; unique per `pi acp` process.
  pub generation: u64,
  /// The editor's request id of the running `session/prompt`.
  pub prompt: Option<Value>,
  pub cancelled: bool,
  pub last_assistant: Option<Value>,
  pub tools: HashMap<String, Tool>,
  /// "Always" permission answers by tool name.
  pub always: HashMap<String, bool>,
  pub models: Value,
  pub model: String,
  pub levels: Value,
  /// The thinking level; empty until the session has opened.
  pub thought: String,
}

pub struct Tool {
  /// The `tool_call` update sent to the editor, reused for permission requests.
  pub call: Value,
  pub name: String,
  pub diffs: Vec<Value>,
  /// The child session a `subagent` tool call works on.
  pub session: Option<String>,
}

/// A child session running a task for its parent's `subagent` tool call.
pub struct Work {
  pub parent: String,
  pub ui_id: Value,
  pub task: String,
}

pub struct Pi {
  child: Child,
  stdin: ChildStdin,
}

impl Session {
  pub fn new(
    cwd: PathBuf,
    directories: Vec<PathBuf>,
    mcp_servers: Option<&Value>,
    fork_from: Option<String>,
    subagents: bool,
  ) -> Session {
    let config = json!({
      "mcpServers": mcp_servers_for_pi(mcp_servers),
      "directories": directories,
      "subagents": subagents,
    });
    Session {
      cwd,
      directories,
      config,
      fork_from,
      parent: None,
      name: None,
      next_child: 0,
      work: None,
      mode: Mode::Ask,
      pi: None,
      generation: 0,
      prompt: None,
      cancelled: false,
      last_assistant: None,
      tools: HashMap::new(),
      always: HashMap::new(),
      models: Value::Null,
      model: String::new(),
      levels: Value::Null,
      thought: String::new(),
    }
  }

  /// A child session under `parent` with the same folder, MCP servers, additional
  /// folders, mode and model, but no subagent tool of its own. `name` names a new child;
  /// an existing one keeps its name.
  pub fn child(
    parent: &Session,
    parent_id: &str,
    name: Option<String>,
  ) -> Session {
    let mut config = parent.config.clone();
    config["subagents"] = json!(false);
    Session {
      cwd: parent.cwd.clone(),
      directories: parent.directories.clone(),
      config,
      fork_from: None,
      parent: Some(parent_id.to_owned()),
      name,
      next_child: 0,
      work: None,
      mode: parent.mode,
      pi: None,
      generation: 0,
      prompt: None,
      cancelled: false,
      last_assistant: None,
      tools: HashMap::new(),
      always: parent.always.clone(),
      models: Value::Null,
      model: parent.model.clone(),
      levels: Value::Null,
      thought: parent.thought.clone(),
    }
  }

  /// Starts pi in RPC mode for this session; its stdout records arrive as `Event::Pi`.
  pub fn spawn(
    &mut self,
    mut cmd: Command,
    id: &str,
    extension: &Path,
    generation: u64,
    events: &Sender<Event>,
  ) -> anyhow::Result<()> {
    // A child starts on its parent's model; a root session keeps the one in its file.
    let (model, thought) = match self.parent {
      Some(_) => (self.model.as_str(), self.thought.as_str()),
      None => ("", ""),
    };
    cmd
      .args(spawn_args(
        id,
        self.fork_from.take().as_deref(),
        self.name.take().as_deref(),
        model,
        thought,
        extension,
      ))
      .current_dir(&self.cwd)
      .env("PB_ACP_CONFIG", self.config.to_string())
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::inherit());
    let mut child = cmd.spawn().context("start pi")?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
      anyhow::bail!("pi started without piped stdio");
    };

    self.generation = generation;
    let session = id.to_owned();
    let events = events.clone();
    thread::spawn(move || {
      let mut reader = BufReader::new(stdout);
      let mut buf = Vec::new();
      while let Ok(Some(line)) = rpc::read_line(&mut reader, &mut buf) {
        match serde_json::from_slice(line) {
          Ok(record) => {
            if events
              .send(Event::Pi(session.clone(), generation, record))
              .is_err()
            {
              return;
            }
          }
          Err(e) => eprintln!("pi acp: unreadable record from pi: {e}"),
        }
      }
      if events.send(Event::PiExited(session, generation)).is_err() {
        eprintln!("pi acp: pi exited after shutdown");
      }
    });
    self.pi = Some(Pi { child, stdin });
    Ok(())
  }

  pub fn send(
    &mut self,
    command: &Value,
  ) -> anyhow::Result<()> {
    let Some(pi) = &mut self.pi else {
      anyhow::bail!("pi is not running for this session");
    };
    rpc::write(&mut pi.stdin, command).context("send a command to pi")
  }
}

impl Pi {
  pub fn wait(mut self) -> String {
    match self.child.wait() {
      Ok(status) => status.to_string(),
      Err(e) => e.to_string(),
    }
  }
}

/// Pi's arguments for a session; a fork copies `fork_from` into the new session `id`.
fn spawn_args(
  id: &str,
  fork_from: Option<&str>,
  name: Option<&str>,
  model: &str,
  thought: &str,
  extension: &Path,
) -> Vec<OsString> {
  let mut args: Vec<OsString> = Vec::new();
  if let Some(source) = fork_from {
    args.extend(["--fork".into(), source.into()]);
  }
  if let Some(name) = name {
    args.extend(["--name".into(), name.into()]);
  }
  if let Some((provider, model)) = model.split_once('/') {
    args.extend([
      "--provider".into(),
      provider.into(),
      "--model".into(),
      model.into(),
    ]);
  }
  if !thought.is_empty() {
    args.extend(["--thinking".into(), thought.into()]);
  }
  for arg in ["--mode", "rpc", "--session-id", id, "--approve", "-e"] {
    args.push(arg.into());
  }
  args.push(extension.into());
  args
}

/// The id of a parent's `n`th subagent child.
pub fn child_id(
  parent: &str,
  n: u32,
) -> String {
  format!("{parent}.sub{n}")
}

/// Whether `id` is `<parent>.sub<n>`; `session/list` leaves children out.
pub fn is_child(id: &str) -> bool {
  id.rsplit_once(".sub")
    .is_some_and(|(parent, n)| !parent.is_empty() && sub_number(n).is_some())
}

/// `child` is `<parent>.sub<n>` for some number.
pub fn child_number(
  parent: &str,
  child: &str,
) -> Option<u32> {
  sub_number(child.strip_prefix(parent)?.strip_prefix(".sub")?)
}

fn sub_number(n: &str) -> Option<u32> {
  if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
    return None;
  }
  n.parse().ok()
}

/// Whether `child` is a child of `parent` by id.
pub fn is_child_of(
  parent: &str,
  child: &str,
) -> bool {
  child_number(parent, child).is_some()
}

/// The highest child number named by `subagent` tool results in `get_messages` output.
pub fn max_child(
  messages: &Value,
  parent: &str,
) -> u32 {
  let mut max = 0;
  for message in messages
    .get("messages")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
  {
    if let Some(child) = message
      .pointer("/details/sessionId")
      .and_then(Value::as_str)
      && let Some(n) = child_number(parent, child)
    {
      max = max.max(n);
    }
  }
  max
}

/// Closes every pi's stdin (pi's orderly shutdown), then kills those still running
/// after the grace period.
pub fn stop(pis: Vec<Pi>) {
  let mut children: Vec<Child> = pis
    .into_iter()
    .map(|pi| {
      drop(pi.stdin);
      pi.child
    })
    .collect();
  let deadline = Instant::now() + GRACE;
  while Instant::now() < deadline {
    children.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    if children.is_empty() {
      return;
    }
    thread::sleep(Duration::from_millis(50));
  }
  for mut child in children {
    if let Err(e) = child.kill().and_then(|()| child.wait().map(drop)) {
      eprintln!("pi acp: stop pi: {e}");
    }
  }
}

/// A random UUID (v4 layout) for a new session.
pub fn new_id() -> String {
  let a = RandomState::new().hash_one(SystemTime::now());
  let b = RandomState::new().hash_one(std::process::id());
  format!(
    "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
    a >> 32,
    (a >> 16) & 0xffff,
    a & 0xfff,
    (b >> 48) & 0x3fff | 0x8000,
    b & 0xffff_ffff_ffff
  )
}

/// Pi's rule for session ids, which end up in its argv and file names: letters, digits,
/// `.`, `_` and `-`, starting and ending with a letter or digit.
pub fn valid_id(id: &str) -> bool {
  let ends = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
  id.len() <= 128
    && ends(id.chars().next())
    && ends(id.chars().last())
    && id
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// ACP `mcpServers` (`[{name, command, args, env: [{name, value}]}]` or
/// `[{type: "http", name, url, headers}]`) as pi's `mcpServers` map. Names get pi's
/// allowed characters; SSE servers are dropped (pi has no SSE).
fn mcp_servers_for_pi(servers: Option<&Value>) -> Value {
  let pairs = |list: Option<&Value>| -> Map<String, Value> {
    let mut map = Map::new();
    for pair in list.and_then(Value::as_array).into_iter().flatten() {
      if let (Some(name), Some(value)) =
        (pair.get("name").and_then(Value::as_str), pair.get("value"))
      {
        map.insert(name.to_owned(), value.clone());
      }
    }
    map
  };
  let mut out = Map::new();
  for server in servers.and_then(Value::as_array).into_iter().flatten() {
    let Some(name) = server.get("name").and_then(Value::as_str) else {
      continue;
    };
    let name: String = name
      .chars()
      .map(|c| {
        if c.is_ascii_alphanumeric() || c == '-' {
          c
        } else {
          '_'
        }
      })
      .collect();
    let config = match (
      server.get("type").and_then(Value::as_str),
      server.get("url"),
    ) {
      (Some("sse"), _) => continue,
      (_, Some(url)) => json!({"url": url, "headers": pairs(server.get("headers"))}),
      (_, None) => json!({
        "command": server.get("command"),
        "args": server.get("args").unwrap_or(&json!([])),
        "env": pairs(server.get("env")),
      }),
    };
    out.insert(name, config);
  }
  Value::Object(out)
}

/// An ACP prompt (content blocks) as pi's `message` text and `images`. Embedded resources
/// are inlined; resource links become their URI.
pub fn prompt_input(blocks: Option<&Value>) -> (String, Vec<Value>) {
  let mut text = String::new();
  let mut images = Vec::new();
  for block in blocks.and_then(Value::as_array).into_iter().flatten() {
    let field = |key: &str| block.get(key).and_then(Value::as_str);
    match field("type") {
      Some("text") => text.push_str(field("text").unwrap_or_default()),
      Some("image") => {
        if let (Some(data), Some(mime)) = (field("data"), field("mimeType")) {
          images.push(json!({"type": "image", "data": data, "mimeType": mime}));
        }
      }
      Some("resource_link") => text.push_str(field("uri").unwrap_or_default()),
      Some("resource") => {
        let resource = |key: &str| {
          block
            .pointer(&format!("/resource/{key}"))
            .and_then(Value::as_str)
        };
        if let (Some(uri), Some(body)) = (resource("uri"), resource("text")) {
          text.push_str(&["\n<resource uri=\"", uri, "\">\n", body, "\n</resource>\n"].concat());
        }
      }
      _ => {}
    }
  }
  (text, images)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn validates_session_ids() {
    assert!(valid_id(&new_id()));
    assert!(valid_id("a.b_c-1"));
    for bad in ["", "-a", "a-", "../a", "a/b", "a b", ".a", &"a".repeat(129)] {
      assert!(!valid_id(bad), "{bad}");
    }
  }

  #[test]
  fn builds_and_checks_child_ids() {
    let child = child_id("abc", 1);
    assert_eq!(child, "abc.sub1");
    assert!(valid_id(&child));
    assert!(is_child(&child));
    assert!(!is_child("notes.subtle"));
    assert!(!is_child(".sub1"));
    assert!(is_child_of("abc", &child));
    assert_eq!(child_number("abc", &child), Some(1));
    assert!(!is_child_of("abcd", &child));
    assert!(!is_child_of("abc", "abc.sub"));
    assert!(!is_child_of("abc", "abc.sub1.sub2"));
    assert!(!is_child_of("abc", "abc.subx"));
    let messages = json!({"messages": [
      {"role": "toolResult", "details": {"sessionId": "abc.sub2"}},
      {"role": "toolResult", "details": {"sessionId": "other.sub9"}},
      {"role": "toolResult", "details": {"sessionId": "abc.subx"}},
    ]});
    assert_eq!(max_child(&messages, "abc"), 2);
    assert_eq!(max_child(&json!({"messages": []}), "abc"), 0);
  }

  #[test]
  fn builds_spawn_args() {
    let ext = Path::new("/ext");
    assert_eq!(
      spawn_args("new", Some("/s/old.jsonl"), None, "", "", ext),
      [
        "--fork",
        "/s/old.jsonl",
        "--mode",
        "rpc",
        "--session-id",
        "new",
        "--approve",
        "-e",
        "/ext"
      ]
    );
    assert_eq!(
      spawn_args("new", None, Some("subagent: scout"), "", "", ext),
      [
        "--name",
        "subagent: scout",
        "--mode",
        "rpc",
        "--session-id",
        "new",
        "--approve",
        "-e",
        "/ext"
      ]
    );
    assert_eq!(
      spawn_args("new", None, None, "", "", ext).first(),
      Some(&OsString::from("--mode"))
    );
  }

  #[test]
  fn converts_mcp_servers() {
    let acp = json!([
      {"name": "fs tools", "command": "/bin/fs", "args": ["-x"], "env": [{"name": "K", "value": "v"}]},
      {"type": "http", "name": "docs", "url": "https://x/mcp", "headers": [{"name": "Authorization", "value": "Bearer t"}]},
      {"type": "sse", "name": "old", "url": "https://x/sse", "headers": []},
    ]);
    assert_eq!(
      mcp_servers_for_pi(Some(&acp)),
      json!({
        "fs_tools": {"command": "/bin/fs", "args": ["-x"], "env": {"K": "v"}},
        "docs": {"url": "https://x/mcp", "headers": {"Authorization": "Bearer t"}},
      })
    );
    assert_eq!(mcp_servers_for_pi(None), json!({}));
  }

  #[test]
  fn flattens_prompts() {
    let blocks = json!([
      {"type": "text", "text": "Fix "},
      {"type": "resource_link", "name": "a.rs", "uri": "file:///p/a.rs"},
      {"type": "resource", "resource": {"uri": "file:///p/b.rs", "text": "fn b() {}"}},
      {"type": "image", "data": "AAA", "mimeType": "image/png"},
      {"type": "audio", "data": "x", "mimeType": "audio/wav"},
    ]);
    let (text, images) = prompt_input(Some(&blocks));
    assert_eq!(
      text,
      "Fix file:///p/a.rs\n<resource uri=\"file:///p/b.rs\">\nfn b() {}\n</resource>\n"
    );
    assert_eq!(
      images,
      [json!({"type": "image", "data": "AAA", "mimeType": "image/png"})]
    );
  }
}
