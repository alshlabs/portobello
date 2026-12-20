//! `pi acp` is an [ACP](https://agentclientprotocol.com) agent over stdio, for editors.
//!
//! It translates between ACP and pi's RPC mode, running one `pi --mode rpc` child per
//! session in the session's folder. Pi's own tools read and write the disk; the editor's
//! file system and terminal are not used. Sessions are pi's normal sessions, so
//! `pi exec --resume` lists them too. Editors can list, load, resume, fork, rename and
//! delete them (deleting removes pi's session file); a script next to the extension
//! (`sessions.mjs`) looks them up with pi's own session code.
//!
//! A small pi extension, installed into `<PORTOBELLO_HOME>/pi/acp/extension-<hash>/`,
//! registers the editor's MCP servers, tells the model about the editor's additional folders,
//! and routes every tool call through `pi acp`, which allows it, rejects it or asks the
//! editor, depending on the session mode: `ask` (default), `accept-edits` (asks for edits
//! outside the session's folders) or `full`. Reads and searches never ask. Dialogs of the
//! user's other pi extensions become editor forms when the editor supports them.
//!
//! `pi acp --login` opens pi's TUI to log in (`/login`); editors that support terminal
//! login run it for the user.

use std::collections::HashMap;
use std::ffi::OsString;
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
use super::sessions;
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
  /// The output of a `sessions.mjs` command.
  Helper(After, anyhow::Result<Value>),
}

/// What to do with the output of a `sessions.mjs` command.
pub enum After {
  List {
    editor: Value,
    cursor: usize,
  },
  /// `find` the session, then open it.
  Open {
    editor: Value,
    sid: String,
    params: Value,
    how: How,
  },
  Delete {
    editor: Value,
  },
  Title {
    editor: Value,
    title: String,
  },
}

impl After {
  fn editor(&self) -> &Value {
    match self {
      After::List { editor, .. }
      | After::Open { editor, .. }
      | After::Delete { editor }
      | After::Title { editor, .. } => editor,
    }
  }
}

pub enum How {
  Load,
  Resume,
  Fork,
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
    requests: HashMap::new(),
    next_id: 0,
    elicitation: false,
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
      Event::Helper(after, result) => agent.on_helper(after, result),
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
  /// Opening a session: keep the models, then ask for the thinking levels. `load` leaves
  /// the session id out of the reply (`session/load` and `session/resume`).
  Models {
    editor: Value,
    load: bool,
  },
  /// Keep the thinking levels, then continue opening the session (`Some(load)`) or reply
  /// with the config options (`None`, after a model change).
  Levels {
    editor: Value,
    open: Option<bool>,
  },
  /// Reply to the request that opens the session, then list commands.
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
  /// Reply with the config options.
  Options {
    editor: Value,
  },
  Title {
    editor: Value,
    title: String,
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
      | Then::Levels { editor, .. }
      | Then::State { editor, .. }
      | Then::SetModel { editor, .. }
      | Then::Options { editor }
      | Then::Title { editor, .. }
      | Then::Reply { editor } => Some(editor),
      Then::Commands | Then::Prompt | Then::Stats | Then::Ignore => None,
    }
  }
}

/// A request sent to the editor for a dialog of pi's extensions.
struct Request {
  session: String,
  ui_id: Value,
  kind: Kind,
}

enum Kind {
  /// `session/request_permission` for our extension's tool call check.
  Permission { tool: String },
  /// `elicitation/create` for a dialog of another extension, with the dialog's method.
  Elicitation { method: String },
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

fn directories_param(params: &Value) -> Result<Vec<PathBuf>, RpcError> {
  let mut directories = Vec::new();
  for dir in params
    .get("additionalDirectories")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
  {
    let dir = PathBuf::from(dir.as_str().unwrap_or_default());
    if !dir.is_absolute() || !dir.is_dir() {
      return Err(invalid(
        "additionalDirectories must be existing absolute folders",
      ));
    }
    directories.push(dir);
  }
  Ok(directories)
}

fn sid_param(params: &Value) -> Result<&str, RpcError> {
  let sid = str_param(params, "sessionId")?;
  if !session::valid_id(sid) {
    return Err(invalid("invalid sessionId"));
  }
  Ok(sid)
}

/// The session's config options: model and thinking level.
fn config_options(session: &Session) -> Value {
  let options: Vec<Value> = translate::model_option(&session.models, &session.model)
    .into_iter()
    .chain(translate::thought_option(&session.levels, &session.thought))
    .collect();
  Value::from(options)
}

fn permission_response(
  ui_id: &Value,
  allow: bool,
) -> Value {
  let value = if allow { "allow" } else { "reject" };
  json!({"type": "extension_ui_response", "id": ui_id, "value": value})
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
  /// Dialog requests sent to the editor, by JSON-RPC id.
  requests: HashMap<u64, Request>,
  next_id: u64,
  /// The editor shows elicitation forms.
  elicitation: bool,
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
    self.next_id += 1;
    let session = self.sessions.get_mut(sid).context("unknown session")?;
    session.spawn(cmd, sid, &extension, self.next_id, &self.events)
  }

  /// Runs a `sessions.mjs` command on a worker thread, in `cwd` when given; its output
  /// arrives as `Event::Helper`.
  fn helper(
    &self,
    cwd: Option<PathBuf>,
    args: Vec<OsString>,
    after: After,
  ) -> anyhow::Result<()> {
    let extension = extension::install(&self.acp_dir)?;
    let node_dir = self.node_dir.clone();
    let events = self.events.clone();
    thread::spawn(move || {
      let output = sessions::run(&node_dir, &extension, cwd.as_deref(), &args);
      if events.send(Event::Helper(after, output)).is_err() {
        eprintln!("pi acp: a session lookup finished after shutdown");
      }
    });
    Ok(())
  }

  fn on_helper(
    &mut self,
    after: After,
    output: anyhow::Result<Value>,
  ) {
    let output = match output {
      Ok(output) => output,
      Err(e) => {
        self.reply_error(after.editor(), &format!("{e:#}"));
        return;
      }
    };
    match after {
      After::List { editor, cursor } => self.reply(&editor, &sessions::page(&output, cursor)),
      After::Delete { editor } => self.reply(&editor, &json!({})),
      After::Title { editor, title } => {
        if output.is_null() {
          self.write(&rpc::error(
            &editor,
            rpc::RESOURCE_NOT_FOUND,
            "no such session",
          ));
        } else {
          self.reply(&editor, &json!({"title": title}));
        }
      }
      After::Open {
        editor,
        sid,
        params,
        how,
      } => {
        let Value::String(path) = output else {
          let message = format!("no session {sid} in this folder");
          self.write(&rpc::error(&editor, rpc::RESOURCE_NOT_FOUND, &message));
          return;
        };
        let models = json!({"type": "get_available_models"});
        let opened = match how {
          How::Load => {
            let then = Then::Replay {
              editor: editor.clone(),
            };
            self.open(&sid, &params, None, json!({"type": "get_messages"}), then)
          }
          How::Resume => {
            let then = Then::Models {
              editor: editor.clone(),
              load: true,
            };
            self.open(&sid, &params, None, models, then)
          }
          How::Fork => {
            let then = Then::Models {
              editor: editor.clone(),
              load: false,
            };
            self.open(&session::new_id(), &params, Some(path), models, then)
          }
        };
        if let Err(e) = opened {
          self.write(&rpc::error(&editor, e.code, &e.message));
        }
      }
    }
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
      (None, Some(id)) => self.on_answer(id, msg.get("result")),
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
      "initialize" => {
        self.elicitation = params
          .pointer("/clientCapabilities/elicitation/form")
          .is_some_and(|form| !form.is_null());
        Ok(Some(initialize(params)))
      }
      "authenticate" => Ok(Some(json!({}))),
      "session/new" => {
        let sid = session::new_id();
        let then = Then::Models {
          editor: id.clone(),
          load: false,
        };
        let command = json!({"type": "get_available_models"});
        self.open(&sid, params, None, command, then)?;
        Ok(None)
      }
      "session/load" | "session/resume" | "session/fork" | "session/list" | "session/delete"
      | "session/set_title" => self.on_saved_session(method, id, params),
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
        self.close(str_param(params, "sessionId")?);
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
        let value = str_param(params, "value")?;
        let (command, then) = match str_param(params, "configId")? {
          "model" => {
            let (provider, model) = value
              .split_once('/')
              .ok_or_else(|| invalid("unknown model"))?;
            let command = json!({"type": "set_model", "provider": provider, "modelId": model});
            let then = Then::SetModel {
              editor: id.clone(),
              value: value.to_owned(),
            };
            (command, then)
          }
          "thought_level" => {
            let known = self
              .session(sid)?
              .levels
              .get("levels")
              .and_then(Value::as_array)
              .is_some_and(|levels| levels.iter().any(|level| level == value));
            if !known {
              return Err(invalid("unknown thinking level"));
            }
            let command = json!({"type": "set_thinking_level", "level": value});
            (command, Then::Options { editor: id.clone() })
          }
          _ => return Err(invalid("unknown config option")),
        };
        self.session(sid)?;
        self.ensure_running(sid)?;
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

  /// Requests about pi's saved sessions, which look them up with `sessions.mjs` first (pi
  /// would quietly start a new session for an unknown id). The reply comes later.
  fn on_saved_session(
    &mut self,
    method: &str,
    id: &Value,
    params: &Value,
  ) -> Result<Option<Value>, RpcError> {
    match method {
      "session/load" | "session/resume" | "session/fork" => {
        let sid = sid_param(params)?;
        let cwd = cwd_param(params)?;
        directories_param(params)?;
        let how = match method {
          "session/load" => How::Load,
          "session/resume" => How::Resume,
          _ => How::Fork,
        };
        let args = vec!["find".into(), cwd.clone().into_os_string(), sid.into()];
        let after = After::Open {
          editor: id.clone(),
          sid: sid.to_owned(),
          params: params.clone(),
          how,
        };
        self.helper(Some(cwd), args, after)?;
        Ok(None)
      }
      "session/list" => {
        let cursor = sessions::cursor(params).ok_or_else(|| invalid("invalid cursor"))?;
        let cwd = match params.get("cwd") {
          None | Some(Value::Null) => None,
          Some(_) => Some(cwd_param(params)?),
        };
        let mut args = vec![OsString::from("list")];
        args.extend(cwd.clone().map(PathBuf::into_os_string));
        let after = After::List {
          editor: id.clone(),
          cursor,
        };
        self.helper(cwd, args, after)?;
        Ok(None)
      }
      "session/delete" => {
        let sid = sid_param(params)?;
        self.close(sid);
        let after = After::Delete { editor: id.clone() };
        self.helper(None, vec!["delete".into(), sid.into()], after)?;
        Ok(None)
      }
      "session/set_title" => {
        let sid = sid_param(params)?;
        let title = sessions::clean_title(str_param(params, "title")?);
        if title.is_empty() {
          return Err(invalid("the title is empty"));
        }
        // Pi appends to the file of a session it runs, so a running one is renamed through it
        if self.sessions.contains_key(sid) {
          self.ensure_running(sid)?;
          let command = json!({"type": "set_session_name", "name": title});
          let then = Then::Title {
            editor: id.clone(),
            title,
          };
          self.pi(sid, command, then)?;
        } else {
          let args = vec!["title".into(), sid.into(), OsString::from(&title)];
          let after = After::Title {
            editor: id.clone(),
            title,
          };
          self.helper(None, args, after)?;
        }
        Ok(None)
      }
      _ => Err(RpcError {
        code: rpc::METHOD_NOT_FOUND,
        message: format!("unknown method {method}"),
      }),
    }
  }

  /// Starts a session's pi (replacing any open session with the id) and sends it the
  /// first command of opening the session. A fork copies the session file `fork_from`.
  fn open(
    &mut self,
    sid: &str,
    params: &Value,
    fork_from: Option<String>,
    command: Value,
    then: Then,
  ) -> Result<(), RpcError> {
    let cwd = cwd_param(params)?;
    let directories = directories_param(params)?;
    self.close(sid);
    let session = Session::new(cwd, directories, params.get("mcpServers"), fork_from);
    self.sessions.insert(sid.to_owned(), session);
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
      .requests
      .iter()
      .filter(|(_, r)| r.session == sid)
      .map(|(id, _)| *id)
      .collect();
    for id in pending {
      if let Some(request) = self.requests.remove(&id) {
        let response = match request.kind {
          Kind::Permission { .. } => permission_response(&request.ui_id, false),
          Kind::Elicitation { method } => {
            translate::elicitation_answer(&request.ui_id, &method, None)
          }
        };
        self.send_pi(sid, &response);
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

  /// Fails every pi command and dialog request still open for a session.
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
    self.requests.retain(|_, r| r.session != sid);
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
      // Also pi's own changes, e.g. a new model clamping the level; none before the
      // session has opened, when the editor does not know its id yet
      Some("thinking_level_changed") => {
        let Some(session) = self.sessions.get_mut(sid) else {
          return;
        };
        let Some(level) = field("level").filter(|_| !session.thought.is_empty()) else {
          return;
        };
        session.thought = level.to_owned();
        let update = json!({"sessionUpdate": "config_option_update", "configOptions": config_options(session)});
        self.update(sid, &update);
      }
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
    if !ok
      && !matches!(
        then,
        Then::Models { .. } | Then::Levels { .. } | Then::Prompt
      )
    {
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
        let then = Then::Levels {
          editor,
          open: Some(load),
        };
        self.chain(sid, json!({"type": "get_available_thinking_levels"}), then);
      }
      Then::Levels { editor, open } => {
        session.levels = data.clone();
        if let Some(load) = open {
          let then = Then::State { editor, load };
          self.chain(sid, json!({"type": "get_state"}), then);
        } else {
          let result = json!({"configOptions": config_options(session)});
          self.reply(&editor, &result);
        }
      }
      Then::State { editor, load } => {
        session.model = data
          .get("model")
          .and_then(translate::model_value)
          .unwrap_or_default();
        data
          .get("thinkingLevel")
          .and_then(Value::as_str)
          .unwrap_or_default()
          .clone_into(&mut session.thought);
        let mut result =
          json!({"modes": session.mode.state(), "configOptions": config_options(session)});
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
      // The levels depend on the model
      Then::SetModel { editor, value } => {
        session.model = value;
        let then = Then::Levels { editor, open: None };
        self.chain(sid, json!({"type": "get_available_thinking_levels"}), then);
      }
      Then::Options { editor } => {
        let result = json!({"configOptions": config_options(session)});
        self.reply(&editor, &result);
      }
      Then::Title { editor, title } => self.reply(&editor, &json!({"title": title})),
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
      self.on_dialog(sid, record);
      return;
    };
    let Some(session) = self.sessions.get_mut(sid) else {
      return;
    };
    let tool = session.tools.get(tool_call);
    let name = tool.map_or_else(String::new, |t| t.name.clone());
    let inside = tool
      .and_then(|t| t.call.pointer("/rawInput/path"))
      .and_then(Value::as_str)
      .is_none_or(|path| permission::inside(path, &session.cwd, &session.directories));
    if let Some(allow) = permission::decide(session.mode, &name, inside, &session.always) {
      self.send_pi(sid, &permission_response(ui_id, allow));
      return;
    }
    let mut call = tool.map_or_else(|| json!({"toolCallId": tool_call}), |t| t.call.clone());
    if let Some(call) = call.as_object_mut() {
      call.remove("sessionUpdate");
    }
    let params = json!({"sessionId": sid, "toolCall": call, "options": permission::options()});
    self.request(
      sid,
      ui_id,
      Kind::Permission { tool: name },
      "session/request_permission",
      &params,
    );
  }

  /// A dialog of the user's other extensions: a form in the editor when it shows them,
  /// otherwise cancelled so pi goes on.
  fn on_dialog(
    &mut self,
    sid: &str,
    record: &Value,
  ) {
    let ui_id = record.get("id").unwrap_or(&Value::Null);
    let Some(params) = translate::elicitation(sid, record) else {
      return;
    };
    let method = record
      .get("method")
      .and_then(Value::as_str)
      .unwrap_or_default();
    if self.elicitation {
      let kind = Kind::Elicitation {
        method: method.to_owned(),
      };
      self.request(sid, ui_id, kind, "elicitation/create", &params);
    } else {
      self.send_pi(sid, &translate::elicitation_answer(ui_id, method, None));
    }
  }

  fn request(
    &mut self,
    sid: &str,
    ui_id: &Value,
    kind: Kind,
    method: &str,
    params: &Value,
  ) {
    self.next_id += 1;
    let id = self.next_id;
    let request = Request {
      session: sid.to_owned(),
      ui_id: ui_id.clone(),
      kind,
    };
    self.requests.insert(id, request);
    self.write(&rpc::request(id, method, params));
  }

  fn on_answer(
    &mut self,
    id: &Value,
    result: Option<&Value>,
  ) {
    let Some(request) = id.as_u64().and_then(|id| self.requests.remove(&id)) else {
      return;
    };
    let response = match request.kind {
      Kind::Permission { tool } => {
        let (allow, always) = permission::answer(result);
        if always && let Some(session) = self.sessions.get_mut(&request.session) {
          session.always.insert(tool, allow);
        }
        permission_response(&request.ui_id, allow)
      }
      Kind::Elicitation { method } => {
        translate::elicitation_answer(&request.ui_id, &method, result)
      }
    };
    self.send_pi(&request.session, &response);
  }

  fn send_pi(
    &mut self,
    sid: &str,
    command: &Value,
  ) {
    if let Some(session) = self.sessions.get_mut(sid)
      && let Err(e) = session.send(command)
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
      "sessionCapabilities": {
        "close": {},
        "list": {},
        "delete": {},
        "resume": {},
        "fork": {},
        "title": {},
        "additionalDirectories": {},
      },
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
