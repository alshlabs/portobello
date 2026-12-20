//! `pi acp` is an [ACP](https://agentclientprotocol.com) agent over stdio, for editors.
//!
//! It translates between ACP and pi's RPC mode, running one `pi --mode rpc` child per
//! session in the session's folder. Pi's own tools read and write the disk; the editor's
//! file system and terminal are not used. Sessions are pi's normal sessions, so
//! `pi exec --resume` lists them too.
//!
//! A small pi extension, installed into `<PORTOBELLO_HOME>/pi/acp/extension-<hash>/`,
//! registers the editor's MCP servers and routes every tool call through `pi acp`, which
//! allows it, rejects it or asks the editor, depending on the session mode:
//! `ask` (default), `accept-edits` or `full`. Reads and searches never ask.
//!
//! `pi acp --login` opens pi's TUI to log in (`/login`); editors that support terminal
//! login run it for the user.

use std::collections::HashMap;
use std::io;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::mpsc::Sender;
use std::thread;

use anyhow::Context;
use serde_json::Value;
use serde_json::json;

use super::extension;
use super::permission;
use super::permission::Mode;
use super::rpc;
use super::session;
use super::session::Session;
use super::session::Tool;
use super::translate;
use crate::cmd::pi::pi;
use crate::platform::exec::exec;
use crate::platform::home;

/// Title prefix of the extension's permission `select`; the rest is the tool call id.
const PERMISSION: &str = "pb-acp-permission:";

#[derive(Debug, clap::Parser)]
pub struct PiAcpCommand {
  /// Open pi to log in to a provider (`/login`) instead; editors with terminal login run this
  #[arg(long)]
  login: bool,
}

/// Everything the main thread reacts to; reader threads feed it.
pub enum Event {
  Editor(Value),
  EditorUnreadable(String),
  EditorEof,
  /// A record from the pi of a session, tagged with that pi's generation.
  Pi(String, u64, Value),
  PiExited(String, u64),
}

pub fn main(args: &PiAcpCommand) -> anyhow::Result<()> {
  let node_dir = pi::ensure_installed()?;
  if args.login {
    let mut cmd = pi::pi_command(&node_dir)?;
    match exec(&mut cmd).context("run pi")? {}
  }

  let (events, inbox) = mpsc::channel();
  let editor = events.clone();
  thread::spawn(move || read_editor(&editor));

  let mut agent = Agent {
    node_dir,
    acp_dir: home::cmd_home("pi")?.join("acp"),
    events,
    out: io::stdout(),
    out_error: None,
    sessions: HashMap::new(),
    pi_pending: HashMap::new(),
    permissions: HashMap::new(),
    next_id: 0,
  };
  for event in &inbox {
    match event {
      Event::Editor(msg) => agent.on_editor(&msg),
      Event::EditorUnreadable(e) => {
        agent.write(&rpc::error(&Value::Null, rpc::PARSE_ERROR, &e));
      }
      Event::EditorEof => break,
      Event::Pi(sid, generation, record) => {
        if agent
          .sessions
          .get(&sid)
          .is_some_and(|s| s.generation == generation)
        {
          agent.on_pi(&sid, &record);
        }
      }
      Event::PiExited(sid, generation) => agent.on_pi_exited(&sid, generation),
    }
    if agent.out_error.is_some() {
      break;
    }
  }

  let pis = agent
    .sessions
    .values_mut()
    .filter_map(|s| s.pi.take())
    .collect();
  session::stop(pis);
  match agent.out_error {
    Some(e) => Err(e).context("write to the editor"),
    None => Ok(()),
  }
}

fn read_editor(events: &Sender<Event>) {
  let mut reader = BufReader::new(io::stdin());
  let mut buf = Vec::new();
  loop {
    let event = match rpc::read_line(&mut reader, &mut buf) {
      Ok(Some([])) => continue,
      Ok(Some(line)) => match serde_json::from_slice(line) {
        Ok(msg) => Event::Editor(msg),
        Err(e) => Event::EditorUnreadable(e.to_string()),
      },
      Ok(None) => Event::EditorEof,
      Err(e) => {
        eprintln!("pi acp: read from the editor: {e}");
        Event::EditorEof
      }
    };
    let eof = matches!(event, Event::EditorEof);
    if events.send(event).is_err() || eof {
      return;
    }
  }
}

/// What to do with the response to a command sent to pi.
enum Then {
  /// `session/load`: replay `get_messages`, then continue as `Models`.
  Replay {
    editor: Value,
  },
  /// `session/new` and `session/load`: keep the models, then ask for the current one.
  Models {
    editor: Value,
    load: bool,
  },
  /// Reply to `session/new` or `session/load`, then list commands.
  State {
    editor: Value,
    load: bool,
  },
  Commands,
  Prompt,
  SetModel {
    editor: Value,
    value: String,
  },
  /// Reply `{}` to the editor's request.
  Reply {
    editor: Value,
  },
  Stats,
  Ignore,
}

impl Then {
  fn editor(&self) -> Option<&Value> {
    match self {
      Then::Replay { editor }
      | Then::Models { editor, .. }
      | Then::State { editor, .. }
      | Then::SetModel { editor, .. }
      | Then::Reply { editor } => Some(editor),
      Then::Commands | Then::Prompt | Then::Stats | Then::Ignore => None,
    }
  }
}

/// A `session/request_permission` sent to the editor for an extension `select`.
struct Permission {
  session: String,
  ui_id: Value,
  tool: String,
}

struct RpcError {
  code: i64,
  message: String,
}

impl From<anyhow::Error> for RpcError {
  fn from(e: anyhow::Error) -> Self {
    RpcError {
      code: rpc::INTERNAL_ERROR,
      message: format!("{e:#}"),
    }
  }
}

fn invalid(message: &str) -> RpcError {
  RpcError {
    code: rpc::INVALID_PARAMS,
    message: message.to_owned(),
  }
}

fn str_param<'a>(
  params: &'a Value,
  key: &str,
) -> Result<&'a str, RpcError> {
  params
    .get(key)
    .and_then(Value::as_str)
    .ok_or_else(|| invalid(&format!("missing {key}")))
}

fn cwd_param(params: &Value) -> Result<PathBuf, RpcError> {
  let cwd = PathBuf::from(str_param(params, "cwd")?);
  if !cwd.is_absolute() || !cwd.is_dir() {
    return Err(invalid("cwd must be an existing absolute folder"));
  }
  Ok(cwd)
}

struct Agent {
  node_dir: PathBuf,
  acp_dir: PathBuf,
  events: Sender<Event>,
  out: io::Stdout,
  /// Set once writing to the editor fails; the main loop then stops.
  out_error: Option<io::Error>,
  sessions: HashMap<String, Session>,
  /// Commands sent to pi, by their `id`: the session and what to do with the response.
  pi_pending: HashMap<String, (String, Then)>,
  /// Permission requests sent to the editor, by JSON-RPC id.
  permissions: HashMap<u64, Permission>,
  next_id: u64,
}

impl Agent {
  fn write(
    &mut self,
    msg: &Value,
  ) {
    if self.out_error.is_none()
      && let Err(e) = rpc::write(&mut self.out.lock(), msg)
    {
      self.out_error = Some(e);
    }
  }

  fn reply(
    &mut self,
    id: &Value,
    result: &Value,
  ) {
    self.write(&rpc::response(id, result));
  }

  fn reply_error(
    &mut self,
    id: &Value,
    message: &str,
  ) {
    self.write(&rpc::error(id, rpc::INTERNAL_ERROR, message));
  }

  fn update(
    &mut self,
    sid: &str,
    update: &Value,
  ) {
    self.write(&rpc::notification(
      "session/update",
      &json!({"sessionId": sid, "update": update}),
    ));
  }

  fn session(
    &mut self,
    sid: &str,
  ) -> Result<&mut Session, RpcError> {
    self
      .sessions
      .get_mut(sid)
      .ok_or_else(|| invalid(&format!("unknown session {sid}")))
  }

  /// Sends a command to the session's pi; `then` handles its response.
  fn pi(
    &mut self,
    sid: &str,
    mut command: Value,
    then: Then,
  ) -> anyhow::Result<()> {
    self.next_id += 1;
    let id = format!("pb-{}", self.next_id);
    command["id"] = json!(id);
    self
      .sessions
      .get_mut(sid)
      .context("unknown session")?
      .send(&command)?;
    self.pi_pending.insert(id, (sid.to_owned(), then));
    Ok(())
  }

  /// Like `pi`, but a failure goes to the editor's request that the command serves.
  fn chain(
    &mut self,
    sid: &str,
    command: Value,
    then: Then,
  ) {
    let editor = then.editor().cloned();
    if let Err(e) = self.pi(sid, command, then) {
      match editor {
        Some(editor) => self.reply_error(&editor, &format!("{e:#}")),
        None => eprintln!("pi acp: {e:#}"),
      }
    }
  }

  /// Starts the session's pi unless it is running (after a crash, it resumes the session).
  fn ensure_running(
    &mut self,
    sid: &str,
  ) -> anyhow::Result<()> {
    if self.sessions.get(sid).is_some_and(|s| s.pi.is_some()) {
      return Ok(());
    }
    let extension = extension::install(&self.acp_dir)?;
    let cmd = pi::pi_command(&self.node_dir)?;
    let session = self.sessions.get_mut(sid).context("unknown session")?;
    session.spawn(cmd, sid, &extension, &self.events)
  }

  fn on_editor(
    &mut self,
    msg: &Value,
  ) {
    let params = msg.get("params").unwrap_or(&Value::Null);
    match (msg.get("method").and_then(Value::as_str), msg.get("id")) {
      (Some(method), Some(id)) => match self.on_request(method, id, params) {
        Ok(Some(result)) => self.reply(id, &result),
        Ok(None) => {}
        Err(e) => self.write(&rpc::error(id, e.code, &e.message)),
      },
      (Some("session/cancel"), None) => {
        if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
          self.cancel(sid);
        }
      }
      (Some(_), None) => {}
      (None, Some(id)) => self.on_permission_answer(id, msg.get("result")),
      (None, None) => eprintln!("pi acp: ignored a message without method or id"),
    }
  }

  /// Handles an editor request; `Ok(None)` means the reply comes later.
  fn on_request(
    &mut self,
    method: &str,
    id: &Value,
    params: &Value,
  ) -> Result<Option<Value>, RpcError> {
    match method {
      "initialize" => Ok(Some(initialize(params))),
      "authenticate" => Ok(Some(json!({}))),
      "session/new" => {
        let sid = session::new_id();
        let then = Then::Models {
          editor: id.clone(),
          load: false,
        };
        self.open(&sid, params, json!({"type": "get_available_models"}), then)?;
        Ok(None)
      }
      "session/load" => {
        let sid = str_param(params, "sessionId")?;
        if !session::valid_id(sid) {
          return Err(invalid("invalid sessionId"));
        }
        let then = Then::Replay { editor: id.clone() };
        self.open(sid, params, json!({"type": "get_messages"}), then)?;
        Ok(None)
      }
      "session/prompt" => {
        let sid = str_param(params, "sessionId")?;
        if self.session(sid)?.prompt.is_some() {
          return Err(invalid("a prompt is already running in this session"));
        }
        self.ensure_running(sid)?;
        let (message, images) = session::prompt_input(params.get("prompt"));
        let session = self.session(sid)?;
        session.prompt = Some(id.clone());
        session.cancelled = false;
        session.last_assistant = None;
        let command = json!({"type": "prompt", "message": message, "images": images});
        if let Err(e) = self.pi(sid, command, Then::Prompt) {
          self.session(sid)?.prompt = None;
          return Err(e.into());
        }
        Ok(None)
      }
      "session/close" => {
        let sid = str_param(params, "sessionId")?;
        self.session(sid)?;
        self.close(sid);
        Ok(Some(json!({})))
      }
      "session/set_mode" => {
        let sid = str_param(params, "sessionId")?;
        let mode =
          Mode::parse(str_param(params, "modeId")?).ok_or_else(|| invalid("unknown mode"))?;
        self.session(sid)?.mode = mode;
        Ok(Some(json!({})))
      }
      "session/set_config_option" => {
        let sid = str_param(params, "sessionId")?;
        if str_param(params, "configId")? != "model" {
          return Err(invalid("unknown config option"));
        }
        let value = str_param(params, "value")?;
        let (provider, model) = value
          .split_once('/')
          .ok_or_else(|| invalid("unknown model"))?;
        self.session(sid)?;
        self.ensure_running(sid)?;
        let command = json!({"type": "set_model", "provider": provider, "modelId": model});
        let then = Then::SetModel {
          editor: id.clone(),
          value: value.to_owned(),
        };
        self.pi(sid, command, then)?;
        Ok(None)
      }
      // opencode's extension for steering a running turn
      "_session/steering" => {
        let sid = str_param(params, "sessionId")?;
        self.session(sid)?;
        self.ensure_running(sid)?;
        let (message, images) = session::prompt_input(params.get("prompt"));
        let command = json!({"type": "steer", "message": message, "images": images});
        self.pi(sid, command, Then::Reply { editor: id.clone() })?;
        Ok(None)
      }
      _ => Err(RpcError {
        code: rpc::METHOD_NOT_FOUND,
        message: format!("unknown method {method}"),
      }),
    }
  }

  /// Starts a session's pi (replacing any open session with the id) and sends it the
  /// first command of `session/new` or `session/load`.
  fn open(
    &mut self,
    sid: &str,
    params: &Value,
    command: Value,
    then: Then,
  ) -> Result<(), RpcError> {
    let cwd = cwd_param(params)?;
    self.close(sid);
    self
      .sessions
      .insert(sid.to_owned(), Session::new(cwd, params.get("mcpServers")));
    let started = self
      .ensure_running(sid)
      .and_then(|()| self.pi(sid, command, then));
    if let Err(e) = started {
      self.close(sid);
      return Err(e.into());
    }
    Ok(())
  }

  fn cancel(
    &mut self,
    sid: &str,
  ) {
    let Some(session) = self.sessions.get_mut(sid) else {
      return;
    };
    if session.prompt.is_none() {
      return;
    }
    session.cancelled = true;
    let pending: Vec<u64> = self
      .permissions
      .iter()
      .filter(|(_, p)| p.session == sid)
      .map(|(id, _)| *id)
      .collect();
    for id in pending {
      if let Some(permission) = self.permissions.remove(&id) {
        self.answer_pi(sid, &permission.ui_id, false);
      }
    }
    self.chain(sid, json!({"type": "abort"}), Then::Ignore);
  }

  /// Ends a session: its prompt is cancelled and its pi stopped.
  fn close(
    &mut self,
    sid: &str,
  ) {
    let Some(mut session) = self.sessions.remove(sid) else {
      return;
    };
    if let Some(prompt) = session.prompt.take() {
      self.reply(&prompt, &json!({"stopReason": "cancelled"}));
    }
    self.fail_pending(sid, "the session was closed");
    session::stop(session.pi.into_iter().collect());
  }

  /// Fails every pi command and permission request still open for a session.
  fn fail_pending(
    &mut self,
    sid: &str,
    message: &str,
  ) {
    let ids: Vec<String> = self
      .pi_pending
      .iter()
      .filter(|(_, (s, _))| s == sid)
      .map(|(id, _)| id.clone())
      .collect();
    for id in ids {
      if let Some((_, then)) = self.pi_pending.remove(&id)
        && let Some(editor) = then.editor()
      {
        self.reply_error(editor, message);
      }
    }
    self.permissions.retain(|_, p| p.session != sid);
  }

  fn on_pi_exited(
    &mut self,
    sid: &str,
    generation: u64,
  ) {
    let Some(session) = self.sessions.get_mut(sid) else {
      return;
    };
    if session.generation != generation {
      return;
    }
    let status = session
      .pi
      .take()
      .map_or_else(String::new, session::Pi::wait);
    let prompt = session.prompt.take();
    session.tools.clear();
    let message = format!("pi exited ({status}); the next prompt restarts it");
    eprintln!("pi acp: {message}");
    if let Some(prompt) = prompt {
      self.reply_error(&prompt, &message);
    }
    self.fail_pending(sid, &message);
  }

  fn on_pi(
    &mut self,
    sid: &str,
    record: &Value,
  ) {
    let field = |key: &str| record.get(key).and_then(Value::as_str);
    match field("type") {
      Some("response") => {
        if let Some((_, then)) = field("id").and_then(|id| self.pi_pending.remove(id)) {
          self.on_pi_response(sid, then, record);
        }
      }
      Some("message_update") => {
        if let Some(update) = translate::message_chunk(record) {
          self.update(sid, &update);
        }
      }
      Some("message_end") => {
        let message = record.get("message");
        if message.and_then(|m| m.get("role")).and_then(Value::as_str) == Some("assistant")
          && let Some(session) = self.sessions.get_mut(sid)
        {
          session.last_assistant = message.cloned();
        }
      }
      Some("tool_execution_start") => {
        let (Some(id), Some(name), Some(session)) = (
          field("toolCallId"),
          field("toolName"),
          self.sessions.get_mut(sid),
        ) else {
          return;
        };
        let args = record.get("args").unwrap_or(&Value::Null);
        let diffs = permission::diffs(name, args, &session.cwd);
        let call = translate::tool_call(id, name, args, &session.cwd, &diffs);
        session.tools.insert(
          id.to_owned(),
          Tool {
            call: call.clone(),
            name: name.to_owned(),
            diffs,
          },
        );
        self.update(sid, &call);
      }
      Some("tool_execution_update") => self.update(sid, &translate::tool_progress(record)),
      Some("tool_execution_end") => {
        let Some(id) = field("toolCallId") else {
          return;
        };
        let tool = self.sessions.get_mut(sid).and_then(|s| s.tools.remove(id));
        let is_error = record.get("isError").and_then(Value::as_bool) == Some(true);
        let diffs = tool.map_or_else(Vec::new, |tool| tool.diffs);
        self.update(
          sid,
          &translate::tool_end(id, record.get("result"), is_error, &diffs),
        );
      }
      Some("session_info_changed") => self.update(sid, &translate::session_info(record)),
      Some("agent_settled") => {
        let aborted = record.get("aborted").and_then(Value::as_bool) == Some(true);
        self.settle(sid, aborted);
      }
      Some("extension_ui_request") => self.on_ui_request(sid, record),
      Some("extension_error") => eprintln!("pi acp: extension error: {record}"),
      _ => {}
    }
  }

  fn settle(
    &mut self,
    sid: &str,
    aborted: bool,
  ) {
    let Some(session) = self.sessions.get_mut(sid) else {
      return;
    };
    let Some(prompt) = session.prompt.take() else {
      return;
    };
    let stop = translate::stop_reason(
      session.cancelled || aborted,
      session.last_assistant.as_ref(),
    );
    session.cancelled = false;
    session.last_assistant = None;
    match stop {
      Ok(reason) => self.reply(&prompt, &json!({"stopReason": reason})),
      Err(message) => self.reply_error(&prompt, &message),
    }
    self.chain(sid, json!({"type": "get_session_stats"}), Then::Stats);
  }

  fn on_pi_response(
    &mut self,
    sid: &str,
    then: Then,
    record: &Value,
  ) {
    let ok = record.get("success").and_then(Value::as_bool) == Some(true);
    let data = record.get("data").unwrap_or(&Value::Null);
    let error = record
      .get("error")
      .and_then(Value::as_str)
      .unwrap_or("pi rejected the command");
    if !ok && !matches!(then, Then::Models { .. } | Then::Prompt) {
      match then.editor() {
        Some(editor) => self.reply_error(editor, error),
        None => eprintln!("pi acp: {error}"),
      }
      return;
    }
    let Some(session) = self.sessions.get_mut(sid) else {
      return;
    };
    match then {
      Then::Replay { editor } => {
        for update in translate::replay(data, &session.cwd) {
          self.update(sid, &update);
        }
        let then = Then::Models { editor, load: true };
        self.chain(sid, json!({"type": "get_available_models"}), then);
      }
      Then::Models { editor, load } => {
        // Without models (e.g. nothing logged in yet) the session still opens
        session.models = data.clone();
        self.chain(
          sid,
          json!({"type": "get_state"}),
          Then::State { editor, load },
        );
      }
      Then::State { editor, load } => {
        session.model = data
          .get("model")
          .and_then(translate::model_value)
          .unwrap_or_default();
        let mut result = json!({"modes": session.mode.state()});
        if let Some(option) = translate::model_option(&session.models, &session.model) {
          result["configOptions"] = json!([option]);
        }
        if !load {
          result["sessionId"] = json!(sid);
        }
        self.reply(&editor, &result);
        self.chain(sid, json!({"type": "get_commands"}), Then::Commands);
      }
      Then::Commands => self.update(sid, &translate::commands(data)),
      Then::Prompt => {
        let handled = data.get("disposition").and_then(Value::as_str) == Some("handled");
        if !ok || handled {
          let prompt = session.prompt.take();
          if let Some(prompt) = prompt {
            if ok {
              self.reply(&prompt, &json!({"stopReason": "end_turn"}));
            } else {
              self.reply_error(&prompt, error);
            }
          }
        }
      }
      Then::SetModel { editor, value } => {
        session.model = value;
        let options: Vec<Value> = translate::model_option(&session.models, &session.model)
          .into_iter()
          .collect();
        self.reply(&editor, &json!({"configOptions": options}));
      }
      Then::Reply { editor } => self.reply(&editor, &json!({})),
      Then::Stats => {
        if let Some(update) = translate::usage(data) {
          self.update(sid, &update);
        }
      }
      Then::Ignore => {}
    }
  }

  fn on_ui_request(
    &mut self,
    sid: &str,
    record: &Value,
  ) {
    let field = |key: &str| record.get(key).and_then(Value::as_str);
    let ui_id = record.get("id").unwrap_or(&Value::Null);
    let tool_call = field("title")
      .and_then(|title| title.strip_prefix(PERMISSION))
      .filter(|_| field("method") == Some("select"));
    let Some(tool_call) = tool_call else {
      // Dialogs from the user's other extensions have no editor UI here; let them go on
      if matches!(
        field("method"),
        Some("select" | "confirm" | "input" | "editor")
      ) {
        let response = json!({"type": "extension_ui_response", "id": ui_id, "cancelled": true});
        if let Some(session) = self.sessions.get_mut(sid)
          && let Err(e) = session.send(&response)
        {
          eprintln!("pi acp: {e:#}");
        }
      }
      return;
    };
    let Some(session) = self.sessions.get_mut(sid) else {
      return;
    };
    let tool = session.tools.get(tool_call);
    let name = tool.map_or_else(String::new, |t| t.name.clone());
    if let Some(allow) = permission::decide(session.mode, &name, &session.always) {
      self.answer_pi(sid, ui_id, allow);
      return;
    }
    let mut call = tool.map_or_else(|| json!({"toolCallId": tool_call}), |t| t.call.clone());
    if let Some(call) = call.as_object_mut() {
      call.remove("sessionUpdate");
    }
    self.next_id += 1;
    let id = self.next_id;
    self.permissions.insert(
      id,
      Permission {
        session: sid.to_owned(),
        ui_id: ui_id.clone(),
        tool: name,
      },
    );
    let params = json!({"sessionId": sid, "toolCall": call, "options": permission::options()});
    self.write(&rpc::request(id, "session/request_permission", &params));
  }

  fn on_permission_answer(
    &mut self,
    id: &Value,
    result: Option<&Value>,
  ) {
    let Some(permission) = id.as_u64().and_then(|id| self.permissions.remove(&id)) else {
      return;
    };
    let (allow, always) = permission::answer(result);
    if always && let Some(session) = self.sessions.get_mut(&permission.session) {
      session.always.insert(permission.tool, allow);
    }
    self.answer_pi(&permission.session, &permission.ui_id, allow);
  }

  fn answer_pi(
    &mut self,
    sid: &str,
    ui_id: &Value,
    allow: bool,
  ) {
    let value = if allow { "allow" } else { "reject" };
    let response = json!({"type": "extension_ui_response", "id": ui_id, "value": value});
    if let Some(session) = self.sessions.get_mut(sid)
      && let Err(e) = session.send(&response)
    {
      eprintln!("pi acp: {e:#}");
    }
  }
}

fn initialize(params: &Value) -> Value {
  let client = params.get("clientCapabilities");
  let terminal = client.and_then(|c| c.pointer("/auth/terminal")) == Some(&Value::Bool(true));
  let terminal_meta =
    client.and_then(|c| c.pointer("/_meta/terminal-auth")) == Some(&Value::Bool(true));
  let mut auth_methods = Vec::new();
  if terminal || terminal_meta {
    let mut method = json!({
      "id": "pi-login",
      "name": "Log in with pi",
      "description": "Opens pi: run /login, then quit pi",
    });
    if terminal {
      method["type"] = json!("terminal");
      method["args"] = json!(["--login"]);
    }
    if terminal_meta && let Ok(exe) = std::env::current_exe() {
      let args: Vec<String> = std::env::args()
        .skip(1)
        .chain(["--login".to_owned()])
        .collect();
      method["_meta"] =
        json!({"terminal-auth": {"command": exe, "args": args, "label": "pi login"}});
    }
    auth_methods.push(method);
  }
  json!({
    "protocolVersion": 1,
    "agentCapabilities": {
      "loadSession": true,
      "promptCapabilities": {"image": true, "audio": false, "embeddedContext": true},
      "mcpCapabilities": {"http": true, "sse": false},
      "sessionCapabilities": {"close": {}},
    },
    "authMethods": auth_methods,
    "agentInfo": {"name": "pi (portobello)", "version": env!("CARGO_PKG_VERSION")},
    "_meta": {"steering": {"supported": true}},
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn offers_terminal_login_only_when_supported() {
    let plain = initialize(&json!({"protocolVersion": 1, "clientCapabilities": {}}));
    assert_eq!(plain["authMethods"], json!([]));
    assert_eq!(plain["agentCapabilities"]["loadSession"], true);

    let terminal = initialize(&json!({"clientCapabilities": {"auth": {"terminal": true}}}));
    assert_eq!(terminal["authMethods"][0]["type"], "terminal");
    assert_eq!(terminal["authMethods"][0]["args"], json!(["--login"]));

    let meta = initialize(&json!({"clientCapabilities": {"_meta": {"terminal-auth": true}}}));
    assert!(meta["authMethods"][0]["_meta"]["terminal-auth"]["command"].is_string());
    assert_eq!(meta["authMethods"][0].get("type"), None);
  }
}
