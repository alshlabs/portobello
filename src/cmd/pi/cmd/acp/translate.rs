//! Pi RPC events and responses to ACP `session/update` payloads. Pure functions.

use std::path::Path;

use serde_json::Value;
use serde_json::json;

/// `agent_message_chunk` / `agent_thought_chunk` for a pi `message_update`.
pub fn message_chunk(event: &Value) -> Option<Value> {
  let update = event.get("assistantMessageEvent")?;
  let kind = match update.get("type")?.as_str()? {
    "text_delta" => "agent_message_chunk",
    "thinking_delta" => "agent_thought_chunk",
    _ => return None,
  };
  let text = update.get("delta")?.as_str()?;
  Some(chunk(kind, text))
}

fn chunk(
  kind: &str,
  text: &str,
) -> Value {
  json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}})
}

/// A `tool_call` for a tool that is about to run.
pub fn tool_call(
  id: &str,
  name: &str,
  args: &Value,
  cwd: &Path,
  diffs: &[Value],
) -> Value {
  let kind = match name {
    "read" => "read",
    "edit" | "write" => "edit",
    "bash" | "powershell" => "execute",
    "grep" | "find" | "ls" => "search",
    _ => "other",
  };
  let detail = ["path", "command", "pattern"]
    .iter()
    .find_map(|key| args.get(key).and_then(Value::as_str));
  let title = match detail {
    Some(detail) => format!("{name} {detail}"),
    None => name.to_owned(),
  };
  let locations: Vec<Value> = args
    .get("path")
    .and_then(Value::as_str)
    .map(|path| json!({"path": cwd.join(path)}))
    .into_iter()
    .collect();
  json!({
    "sessionUpdate": "tool_call",
    "toolCallId": id,
    "title": title,
    "kind": kind,
    "status": "pending",
    "locations": locations,
    "content": diffs,
    "rawInput": args,
  })
}

/// A `tool_call_update` for a pi `tool_execution_update`. Pi's partial results are
/// snapshots, so the content replaces the previous one.
pub fn tool_progress(event: &Value) -> Value {
  json!({
    "sessionUpdate": "tool_call_update",
    "toolCallId": event.get("toolCallId"),
    "status": "in_progress",
    "content": content(event.get("partialResult")),
  })
}

/// The final `tool_call_update`: a successful edit or write shows its diffs.
pub fn tool_end(
  id: &str,
  result: Option<&Value>,
  is_error: bool,
  diffs: &[Value],
) -> Value {
  let (status, content) = match (is_error, diffs.is_empty()) {
    (true, _) => ("failed", content(result)),
    (false, false) => ("completed", diffs.to_vec()),
    (false, true) => ("completed", content(result)),
  };
  json!({
    "sessionUpdate": "tool_call_update",
    "toolCallId": id,
    "status": status,
    "content": content,
  })
}

/// Pi text and image blocks as ACP tool call content.
fn content(result: Option<&Value>) -> Vec<Value> {
  let blocks = result
    .and_then(|result| result.get("content"))
    .and_then(Value::as_array);
  blocks
    .into_iter()
    .flatten()
    .filter_map(block)
    .map(|block| json!({"type": "content", "content": block}))
    .collect()
}

/// One pi text or image block as an ACP content block; anything else is dropped.
fn block(block: &Value) -> Option<Value> {
  match block.get("type")?.as_str()? {
    "text" => Some(json!({"type": "text", "text": block.get("text")?})),
    "image" => Some(json!({
      "type": "image",
      "data": block.get("data")?,
      "mimeType": block.get("mimeType")?,
    })),
    _ => None,
  }
}

pub fn session_info(event: &Value) -> Value {
  json!({"sessionUpdate": "session_info_update", "title": event.get("name")})
}

/// The ACP stop reason once pi settles, from the last assistant message; a provider error
/// is `Err(message)`.
pub fn stop_reason(
  cancelled: bool,
  last: Option<&Value>,
) -> Result<&'static str, String> {
  if cancelled {
    return Ok("cancelled");
  }
  let reason = last
    .and_then(|message| message.get("stopReason"))
    .and_then(Value::as_str);
  match reason {
    Some("aborted") => Ok("cancelled"),
    Some("length") => Ok("max_tokens"),
    Some("error") => Err(
      last
        .and_then(|message| message.get("errorMessage"))
        .and_then(Value::as_str)
        .unwrap_or("pi stopped with an error")
        .to_owned(),
    ),
    _ => Ok("end_turn"),
  }
}

/// A `usage_update` from `get_session_stats`, when pi knows the context size.
pub fn usage(stats: &Value) -> Option<Value> {
  let used = stats.pointer("/contextUsage/tokens")?.as_u64()?;
  let size = stats.pointer("/contextUsage/contextWindow")?.as_u64()?;
  let mut update = json!({"sessionUpdate": "usage_update", "used": used, "size": size});
  if let Some(cost) = stats.get("cost").and_then(Value::as_f64) {
    update["cost"] = json!({"amount": cost, "currency": "USD"});
  }
  Some(update)
}

/// `available_commands_update` from `get_commands`.
pub fn commands(data: &Value) -> Value {
  let commands: Vec<Value> = data
    .get("commands")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(|command| {
      Some(json!({
        "name": command.get("name")?.as_str()?,
        "description": command.get("description").and_then(Value::as_str).unwrap_or(""),
      }))
    })
    .collect();
  json!({"sessionUpdate": "available_commands_update", "availableCommands": commands})
}

/// The `model` session config option from `get_available_models` and the current model.
/// Values are `<provider>/<id>`.
pub fn model_option(
  models: &Value,
  current: &str,
) -> Option<Value> {
  let options: Vec<Value> = models
    .get("models")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(|model| {
      let value = model_value(model)?;
      let name = model.get("name").and_then(Value::as_str).unwrap_or(&value);
      Some(
        json!({"value": value, "name": format!("{name} ({})", model.get("provider")?.as_str()?)}),
      )
    })
    .collect();
  if options.is_empty() {
    return None;
  }
  Some(json!({
    "id": "model",
    "name": "Model",
    "category": "model",
    "type": "select",
    "currentValue": current,
    "options": options,
  }))
}

/// `<provider>/<id>` of a pi model object.
pub fn model_value(model: &Value) -> Option<String> {
  let provider = model.get("provider")?.as_str()?;
  let id = model.get("id")?.as_str()?;
  Some(format!("{provider}/{id}"))
}

/// The `thought_level` session config option from `get_available_thinking_levels`; none when
/// the model has no choice.
pub fn thought_option(
  levels: &Value,
  current: &str,
) -> Option<Value> {
  let options: Vec<Value> = levels
    .get("levels")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(|level| json!({"value": level, "name": level}))
    .collect();
  if options.len() < 2 {
    return None;
  }
  Some(json!({
    "id": "thought_level",
    "name": "Thinking",
    "category": "thought_level",
    "type": "select",
    "currentValue": current,
    "options": options,
  }))
}

/// `elicitation/create` params (form mode) for a pi extension dialog; `None` for methods that
/// are not dialogs. The answer is always the property `value`.
pub fn elicitation(
  sid: &str,
  request: &Value,
) -> Option<Value> {
  let text = |key: &str| request.get(key).and_then(Value::as_str);
  let title = text("title").unwrap_or_default();
  let property = match text("method")? {
    "select" => {
      let options: Vec<&str> = request
        .get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
      json!({"type": "string", "title": title, "enum": options})
    }
    "confirm" => json!({"type": "boolean", "title": title, "description": text("message")}),
    "input" => json!({"type": "string", "title": title, "description": text("placeholder")}),
    "editor" => json!({"type": "string", "title": title, "default": text("prefill")}),
    _ => return None,
  };
  Some(json!({
    "sessionId": sid,
    "mode": "form",
    "message": title,
    "requestedSchema": {
      "type": "object",
      "properties": {"value": property},
      "required": ["value"],
    },
  }))
}

/// The `extension_ui_response` for an editor's answer to `elicitation`. Anything but an
/// accepted value of the right type cancels the dialog.
pub fn elicitation_answer(
  ui_id: &Value,
  method: &str,
  result: Option<&Value>,
) -> Value {
  let mut response = json!({"type": "extension_ui_response", "id": ui_id});
  let value = result
    .filter(|result| result.get("action").and_then(Value::as_str) == Some("accept"))
    .and_then(|result| result.pointer("/content/value"));
  match (method, value) {
    ("confirm", Some(Value::Bool(confirmed))) => response["confirmed"] = json!(confirmed),
    ("select" | "input" | "editor", Some(Value::String(value))) => response["value"] = json!(value),
    _ => response["cancelled"] = json!(true),
  }
  response
}

/// Updates that replay a loaded conversation from `get_messages`.
pub fn replay(
  messages: &Value,
  cwd: &Path,
) -> Vec<Value> {
  let mut out = Vec::new();
  for message in messages
    .get("messages")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
  {
    let content = message.get("content");
    match message.get("role").and_then(Value::as_str) {
      Some("user") => {
        if let Some(text) = content.and_then(Value::as_str) {
          out.push(chunk("user_message_chunk", text));
        }
        for block in content
          .and_then(Value::as_array)
          .into_iter()
          .flatten()
          .filter_map(block)
        {
          out.push(json!({"sessionUpdate": "user_message_chunk", "content": block}));
        }
      }
      Some("assistant") => {
        for part in content.and_then(Value::as_array).into_iter().flatten() {
          let text = |key: &str| part.get(key).and_then(Value::as_str);
          match part.get("type").and_then(Value::as_str) {
            Some("text") => out.extend(text("text").map(|t| chunk("agent_message_chunk", t))),
            Some("thinking") => {
              out.extend(text("thinking").map(|t| chunk("agent_thought_chunk", t)));
            }
            Some("toolCall") => {
              if let (Some(id), Some(name)) = (text("id"), text("name")) {
                let args = part.get("arguments").unwrap_or(&Value::Null);
                out.push(tool_call(id, name, args, cwd, &[]));
              }
            }
            _ => {}
          }
        }
      }
      Some("toolResult") => {
        if let Some(id) = message.get("toolCallId").and_then(Value::as_str) {
          let is_error = message.get("isError").and_then(Value::as_bool) == Some(true);
          out.push(tool_end(id, Some(message), is_error, &[]));
        }
      }
      _ => {}
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn streams_text_and_thinking() {
    let text = json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "Hello"}});
    assert_eq!(
      message_chunk(&text),
      Some(
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hello"}})
      )
    );
    let thinking = json!({"type": "message_update", "assistantMessageEvent": {"type": "thinking_delta", "delta": "hm"}});
    assert_eq!(
      message_chunk(&thinking).and_then(|u| u.get("sessionUpdate").cloned()),
      Some(json!("agent_thought_chunk"))
    );
    let start = json!({"type": "message_update", "assistantMessageEvent": {"type": "text_start"}});
    assert_eq!(message_chunk(&start), None);
  }

  #[test]
  fn tool_calls_get_kinds_titles_and_locations() {
    let call = tool_call(
      "c1",
      "read",
      &json!({"path": "src/a.rs"}),
      Path::new("/p"),
      &[],
    );
    assert_eq!(call["kind"], "read");
    assert_eq!(call["title"], "read src/a.rs");
    assert_eq!(call["locations"], json!([{"path": "/p/src/a.rs"}]));
    let bash = tool_call(
      "c2",
      "bash",
      &json!({"command": "ls -la"}),
      Path::new("/p"),
      &[],
    );
    assert_eq!(bash["kind"], "execute");
    assert_eq!(bash["title"], "bash ls -la");
    assert_eq!(bash["locations"], json!([]));
    assert_eq!(
      tool_call("c3", "mcp__x__y", &json!({}), Path::new("/p"), &[])["kind"],
      "other"
    );
    assert_eq!(
      tool_call("c4", "grep", &json!({}), Path::new("/p"), &[])["kind"],
      "search"
    );
  }

  #[test]
  fn tool_updates_carry_content() {
    let event = json!({"type": "tool_execution_update", "toolCallId": "c1", "partialResult": {"content": [{"type": "text", "text": "out"}], "details": {}}});
    assert_eq!(
      tool_progress(&event)["content"],
      json!([{"type": "content", "content": {"type": "text", "text": "out"}}])
    );
    let result = json!({"content": [{"type": "text", "text": "boom", "textSignature": "x"}]});
    let failed = tool_end("c1", Some(&result), true, &[json!({"type": "diff"})]);
    assert_eq!(failed["status"], "failed");
    assert_eq!(
      failed["content"][0]["content"],
      json!({"type": "text", "text": "boom"})
    );
    let edited = tool_end("c1", Some(&result), false, &[json!({"type": "diff"})]);
    assert_eq!(edited["content"], json!([{"type": "diff"}]));
  }

  #[test]
  fn maps_stop_reasons() {
    let message =
      |reason: &str| json!({"role": "assistant", "stopReason": reason, "errorMessage": "429"});
    assert_eq!(stop_reason(false, Some(&message("stop"))), Ok("end_turn"));
    assert_eq!(
      stop_reason(false, Some(&message("length"))),
      Ok("max_tokens")
    );
    assert_eq!(
      stop_reason(false, Some(&message("aborted"))),
      Ok("cancelled")
    );
    assert_eq!(stop_reason(true, Some(&message("stop"))), Ok("cancelled"));
    assert_eq!(
      stop_reason(false, Some(&message("error"))),
      Err("429".to_owned())
    );
    assert_eq!(stop_reason(false, None), Ok("end_turn"));
  }

  #[test]
  fn reports_usage_when_known() {
    let stats = json!({"cost": 0.45, "contextUsage": {"tokens": 60_000, "contextWindow": 200_000, "percent": 30}});
    assert_eq!(
      usage(&stats),
      Some(
        json!({"sessionUpdate": "usage_update", "used": 60_000, "size": 200_000, "cost": {"amount": 0.45, "currency": "USD"}})
      )
    );
    assert_eq!(
      usage(&json!({"contextUsage": {"tokens": null, "contextWindow": 1}})),
      None
    );
  }

  #[test]
  fn lists_models_and_commands() {
    let models = json!({"models": [{"id": "m1", "name": "M One", "provider": "p"}, {"id": "bad"}]});
    let option = model_option(&models, "p/m1");
    assert_eq!(
      option.as_ref().map(|o| o["options"].clone()),
      Some(json!([{"value": "p/m1", "name": "M One (p)"}]))
    );
    assert_eq!(model_option(&json!({"models": []}), ""), None);
    let commands =
      commands(&json!({"commands": [{"name": "fix", "description": "Fix"}, {"name": "x"}]}));
    assert_eq!(
      commands["availableCommands"],
      json!([{"name": "fix", "description": "Fix"}, {"name": "x", "description": ""}])
    );
  }

  #[test]
  fn offers_thinking_levels_with_a_choice() {
    let option = thought_option(&json!({"levels": ["off", "high"]}), "high");
    assert_eq!(
      option.as_ref().map(|o| o["options"].clone()),
      Some(json!([{"value": "off", "name": "off"}, {"value": "high", "name": "high"}]))
    );
    assert_eq!(
      option.map(|o| o["currentValue"].clone()),
      Some(json!("high"))
    );
    assert_eq!(thought_option(&json!({"levels": ["off"]}), "off"), None);
  }

  #[test]
  fn dialogs_become_forms() {
    let select = json!({"method": "select", "id": "u1", "title": "Pick", "options": ["a", "b"]});
    let form = elicitation("s1", &select);
    assert_eq!(
      form
        .as_ref()
        .map(|f| f["requestedSchema"]["properties"]["value"].clone()),
      Some(json!({"type": "string", "title": "Pick", "enum": ["a", "b"]}))
    );
    assert_eq!(form.map(|f| f["sessionId"].clone()), Some(json!("s1")));
    let confirm = elicitation(
      "s1",
      &json!({"method": "confirm", "title": "Sure?", "message": "It deletes"}),
    );
    assert_eq!(
      confirm.map(|f| f["requestedSchema"]["properties"]["value"]["type"].clone()),
      Some(json!("boolean"))
    );
    let editor = elicitation(
      "s1",
      &json!({"method": "editor", "title": "Edit", "prefill": "x"}),
    );
    assert_eq!(
      editor.map(|f| f["requestedSchema"]["properties"]["value"]["default"].clone()),
      Some(json!("x"))
    );
    assert_eq!(elicitation("s1", &json!({"method": "notify"})), None);
  }

  #[test]
  fn answers_dialogs() {
    let id = json!("u1");
    let accept = |value: Value| json!({"action": "accept", "content": {"value": value}});
    assert_eq!(
      elicitation_answer(&id, "select", Some(&accept(json!("a")))),
      json!({"type": "extension_ui_response", "id": "u1", "value": "a"})
    );
    assert_eq!(
      elicitation_answer(&id, "confirm", Some(&accept(json!(true))))["confirmed"],
      true
    );
    for (method, result) in [
      ("input", Some(json!({"action": "decline"}))),
      ("input", Some(accept(json!(5)))),
      ("confirm", Some(json!({"action": "cancel"}))),
      ("editor", None),
    ] {
      assert_eq!(
        elicitation_answer(&id, method, result.as_ref())["cancelled"],
        true,
        "{method} {result:?}"
      );
    }
  }

  #[test]
  fn replays_a_conversation() {
    let messages = json!({"messages": [
      {"role": "user", "content": "hi"},
      {"role": "assistant", "content": [
        {"type": "thinking", "thinking": "t"},
        {"type": "text", "text": "a"},
        {"type": "toolCall", "id": "c1", "name": "ls", "arguments": {}},
      ]},
      {"role": "toolResult", "toolCallId": "c1", "toolName": "ls", "content": [{"type": "text", "text": "x"}], "isError": false},
      {"role": "custom"},
    ]});
    let kinds: Vec<Value> = replay(&messages, Path::new("/p"))
      .iter()
      .map(|u| u["sessionUpdate"].clone())
      .collect();
    assert_eq!(
      kinds,
      [
        "user_message_chunk",
        "agent_thought_chunk",
        "agent_message_chunk",
        "tool_call",
        "tool_call_update"
      ]
    );
  }
}
