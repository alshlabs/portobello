use std::io;
use std::io::BufRead;
use std::io::Write;
use std::pin::pin;
use std::thread;

use agent_client_protocol::AcpAgent;
use agent_client_protocol::Agent;
use agent_client_protocol::Client;
use agent_client_protocol::Error;
use agent_client_protocol::ErrorCode;
use agent_client_protocol::Responder;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::util::MatchDispatch;
use agent_client_protocol::v1::ActiveSession;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::SessionMessage;
use agent_client_protocol::v1::SessionSetup;
use agent_client_protocol::v1::schema::ContentBlock;
use agent_client_protocol::v1::schema::ContentChunk;
use agent_client_protocol::v1::schema::InitializeRequest;
use agent_client_protocol::v1::schema::PermissionOption;
use agent_client_protocol::v1::schema::PermissionOptionKind;
use agent_client_protocol::v1::schema::RequestPermissionOutcome;
use agent_client_protocol::v1::schema::RequestPermissionRequest;
use agent_client_protocol::v1::schema::RequestPermissionResponse;
use agent_client_protocol::v1::schema::SelectedPermissionOutcome;
use agent_client_protocol::v1::schema::SessionNotification;
use agent_client_protocol::v1::schema::SessionUpdate;
use anyhow::Context;
use tokio::sync::mpsc;
use tokio::sync::mpsc::UnboundedReceiver;

const PERMISSION_PROMPT: &str = "Allow? [y]es/[a]lways/[N]o: ";

pub async fn connect(agent: AcpAgent) -> anyhow::Result<()> {
  Client
    .v1()
    .name("bento")
    .connect_with(agent, async |cx: ConnectionTo<Agent>| {
      run_connection(cx).await.map_err(Error::from)
    })
    .await
    .context("connect to ACP harness")?;
  Ok(())
}

async fn run_connection(cx: ConnectionTo<Agent>) -> anyhow::Result<()> {
  let mut terminal = Terminal::new(io::stdout());
  let interrupt = tokio::signal::ctrl_c();
  let mut interrupt = pin!(interrupt);
  tokio::select! {
    result = run_session(cx, &mut terminal) => result,
    signal = &mut interrupt => {
      signal.context("listen for ctrl-c")?;
      terminal.line_start()?;
      Ok(())
    }
  }
}

async fn run_session(
  cx: ConnectionTo<Agent>,
  terminal: &mut Terminal<io::Stdout>,
) -> anyhow::Result<()> {
  cx.send_request(InitializeRequest::new(ProtocolVersion::V1))
    .block_task()
    .await
    .context("initialize ACP connection")?;
  cx.build_session_cwd()
    .context("get current directory")?
    .block_task()
    .run_until(async |SessionSetup { mut session, .. }| {
      converse(&mut session, terminal).await.map_err(Error::from)
    })
    .await
    .context("create ACP session")?;
  Ok(())
}

async fn converse(
  session: &mut ActiveSession<'_, Agent>,
  terminal: &mut Terminal<io::Stdout>,
) -> anyhow::Result<()> {
  terminal.push("== Bento ==\n")?;
  let mut lines = stdin_lines();
  loop {
    terminal.prompt("> ")?;
    let Some(line) = read_line(&mut lines).await? else {
      terminal.line_start()?;
      return Ok(());
    };
    terminal.input_read();
    let prompt = line.trim();
    if prompt.is_empty() {
      continue;
    }
    session
      .send_prompt(prompt)
      .context("send prompt to ACP session")?;
    run_turn(session, terminal, &mut lines).await?;
    terminal.line_start()?;
  }
}

async fn run_turn(
  session: &mut ActiveSession<'_, Agent>,
  terminal: &mut Terminal<io::Stdout>,
  lines: &mut UnboundedReceiver<io::Result<String>>,
) -> anyhow::Result<()> {
  loop {
    match session
      .read_update()
      .await
      .context("read ACP session update")?
    {
      SessionMessage::Message(dispatch) => {
        MatchDispatch::new(dispatch.into_raw())
          .if_notification(
            async |notification: SessionNotification| -> Result<(), Error> {
              if let Some(text) = chunk_text(notification.update) {
                terminal.text(&text).map_err(Error::from)?;
              }
              Ok(())
            },
          )
          .await
          .if_request(
            async |request: RequestPermissionRequest,
                   responder: Responder<RequestPermissionResponse>|
                   -> Result<(), Error> {
              ask_permission(request, terminal, lines, responder)
                .await
                .map_err(Error::from)
            },
          )
          .await
          .otherwise_ignore()?;
      }
      SessionMessage::PromptResponse(Ok(_)) => return Ok(()),
      SessionMessage::PromptResponse(Err(error)) => {
        terminal.line_start()?;
        report_prompt_error(&error);
        return Ok(());
      }
      _ => {}
    }
  }
}

async fn ask_permission(
  request: RequestPermissionRequest,
  terminal: &mut Terminal<io::Stdout>,
  lines: &mut UnboundedReceiver<io::Result<String>>,
  responder: Responder<RequestPermissionResponse>,
) -> anyhow::Result<()> {
  let RequestPermissionRequest {
    tool_call, options, ..
  } = request;
  let title = tool_call
    .fields
    .title
    .unwrap_or_else(|| tool_call.tool_call_id.to_string());
  terminal.line_start()?;
  terminal.text(&title)?;
  terminal.line_start()?;
  terminal.prompt(PERMISSION_PROMPT)?;
  let input = read_line(lines).await?;
  terminal.input_read();
  let outcome = choose_permission(input.as_deref().map(str::trim), &options);
  responder
    .respond(RequestPermissionResponse::new(outcome))
    .context("answer permission request")?;
  Ok(())
}

fn choose_permission(
  input: Option<&str>,
  options: &[PermissionOption],
) -> RequestPermissionOutcome {
  let kinds = match input {
    Some(answer) if answer.eq_ignore_ascii_case("y") => [
      PermissionOptionKind::AllowOnce,
      PermissionOptionKind::AllowAlways,
    ],
    Some(answer) if answer.eq_ignore_ascii_case("a") => [
      PermissionOptionKind::AllowAlways,
      PermissionOptionKind::AllowOnce,
    ],
    _ => [
      PermissionOptionKind::RejectOnce,
      PermissionOptionKind::RejectAlways,
    ],
  };
  for kind in kinds {
    for option in options {
      if option.kind == kind {
        return RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
          option.option_id.clone(),
        ));
      }
    }
  }
  RequestPermissionOutcome::Cancelled
}

async fn read_line(
  lines: &mut UnboundedReceiver<io::Result<String>>
) -> anyhow::Result<Option<String>> {
  match lines.recv().await {
    Some(Ok(line)) => Ok(Some(line)),
    Some(Err(error)) => Err(error).context("read stdin"),
    None => Ok(None),
  }
}

fn stdin_lines() -> UnboundedReceiver<io::Result<String>> {
  let (tx, rx) = mpsc::unbounded_channel();
  thread::spawn(move || {
    for line in io::stdin().lock().lines() {
      let failed = line.is_err();
      if tx.send(line).is_err() || failed {
        break;
      }
    }
  });
  rx
}

fn chunk_text(update: SessionUpdate) -> Option<String> {
  match update {
    SessionUpdate::AgentMessageChunk(ContentChunk {
      content: ContentBlock::Text(text),
      ..
    }) => Some(text.text),
    _ => None,
  }
}

fn sanitize(text: &str) -> String {
  text
    .chars()
    .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
    .collect()
}

fn report_prompt_error(error: &Error) {
  eprintln!("bento tui: {error}");
  if error.code == ErrorCode::AUTH_REQUIRED {
    eprintln!("bento tui: log in by running the harness in a terminal");
  }
}

struct Terminal<W: Write> {
  out: W,
  at_line_start: bool,
}

impl<W: Write> Terminal<W> {
  fn new(out: W) -> Self {
    Self {
      out,
      at_line_start: true,
    }
  }

  fn push(
    &mut self,
    text: &str,
  ) -> anyhow::Result<()> {
    self
      .out
      .write_all(text.as_bytes())
      .context("write to stdout")?;
    self.out.flush().context("flush stdout")?;
    if !text.is_empty() {
      self.at_line_start = text.ends_with('\n');
    }
    Ok(())
  }

  fn text(
    &mut self,
    text: &str,
  ) -> anyhow::Result<()> {
    self.push(&sanitize(text))
  }

  fn line_start(&mut self) -> anyhow::Result<()> {
    if !self.at_line_start {
      self.push("\n")?;
    }
    Ok(())
  }

  fn prompt(
    &mut self,
    prompt: &str,
  ) -> anyhow::Result<()> {
    self.push(prompt)
  }

  fn input_read(&mut self) {
    self.at_line_start = true;
  }
}

#[cfg(test)]
mod tests {
  use agent_client_protocol::v1::schema::ImageContent;
  use agent_client_protocol::v1::schema::TextContent;

  use super::*;

  fn option(
    option_id: &str,
    kind: PermissionOptionKind,
  ) -> PermissionOption {
    PermissionOption::new(option_id.to_owned(), option_id, kind)
  }

  fn selected(option_id: &str) -> RequestPermissionOutcome {
    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option_id.to_owned()))
  }

  #[test]
  fn renders_only_agent_message_text() {
    let text = || ContentChunk::new(ContentBlock::Text(TextContent::new("hello")));
    assert_eq!(
      chunk_text(SessionUpdate::AgentMessageChunk(text())),
      Some("hello".to_owned())
    );
    assert_eq!(chunk_text(SessionUpdate::AgentThoughtChunk(text())), None);
    assert_eq!(chunk_text(SessionUpdate::UserMessageChunk(text())), None);
    let image = ContentChunk::new(ContentBlock::Image(ImageContent::new("data", "image/png")));
    assert_eq!(chunk_text(SessionUpdate::AgentMessageChunk(image)), None);
  }

  #[test]
  fn strips_control_characters() {
    assert_eq!(sanitize("a\u{1b}[31mb\r\n\tc\u{7}"), "a[31mb\n\tc");
  }

  #[test]
  fn chooses_permission_by_option_kind() {
    let all = [
      option("allow_once", PermissionOptionKind::AllowOnce),
      option("allow_always", PermissionOptionKind::AllowAlways),
      option("reject_once", PermissionOptionKind::RejectOnce),
      option("reject_always", PermissionOptionKind::RejectAlways),
    ];
    assert_eq!(choose_permission(Some("y"), &all), selected("allow_once"));
    assert_eq!(choose_permission(Some("a"), &all), selected("allow_always"));
    assert_eq!(choose_permission(Some("n"), &all), selected("reject_once"));
    assert_eq!(choose_permission(None, &all), selected("reject_once"));

    let allow_always = [option("allow_always", PermissionOptionKind::AllowAlways)];
    assert_eq!(
      choose_permission(Some("y"), &allow_always),
      selected("allow_always")
    );
    let allow_once = [option("allow_once", PermissionOptionKind::AllowOnce)];
    assert_eq!(
      choose_permission(Some("a"), &allow_once),
      selected("allow_once")
    );
    let reject_always = [option("reject_always", PermissionOptionKind::RejectAlways)];
    assert_eq!(
      choose_permission(None, &reject_always),
      selected("reject_always")
    );
    assert_eq!(
      choose_permission(Some("y"), &[]),
      RequestPermissionOutcome::Cancelled
    );
  }

  #[test]
  fn places_a_newline_only_before_the_next_prompt_when_needed() -> anyhow::Result<()> {
    let mut terminal = Terminal::new(Vec::new());
    terminal.push("== Bento ==\n")?;
    terminal.prompt("> ")?;
    terminal.input_read();
    terminal.text("hello")?;
    terminal.line_start()?;
    terminal.prompt("> ")?;
    terminal.input_read();
    terminal.text("done\n")?;
    terminal.line_start()?;
    assert_eq!(
      String::from_utf8(terminal.out)?,
      "== Bento ==\n> hello\n> done\n"
    );
    Ok(())
  }
}
