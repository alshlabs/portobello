use std::io;
use std::io::BufRead;
use std::io::Write;

use serde_json::Value;
use serde_json::json;

pub const PARSE_ERROR: i64 = -32700;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
pub const RESOURCE_NOT_FOUND: i64 = -32002;

/// Reads one JSONL record into `buf`, splitting only on LF and dropping a trailing CR.
/// Pi requires this: U+2028 and U+2029 are valid inside its JSON strings.
pub fn read_line<'a>(
  reader: &mut impl BufRead,
  buf: &'a mut Vec<u8>,
) -> io::Result<Option<&'a [u8]>> {
  buf.clear();
  if reader.read_until(b'\n', buf)? == 0 {
    return Ok(None);
  }
  let line = buf.strip_suffix(b"\n").unwrap_or(buf);
  Ok(Some(line.strip_suffix(b"\r").unwrap_or(line)))
}

pub fn write(
  out: &mut impl Write,
  msg: &Value,
) -> io::Result<()> {
  serde_json::to_writer(&mut *out, msg)?;
  out.write_all(b"\n")?;
  out.flush()
}

pub fn response(
  id: &Value,
  result: &Value,
) -> Value {
  json!({"jsonrpc": "2.0", "id": id, "result": result})
}

pub fn error(
  id: &Value,
  code: i64,
  message: &str,
) -> Value {
  json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

pub fn request(
  id: u64,
  method: &str,
  params: &Value,
) -> Value {
  json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn notification(
  method: &str,
  params: &Value,
) -> Value {
  json!({"jsonrpc": "2.0", "method": method, "params": params})
}

#[cfg(test)]
mod tests {
  use super::*;

  fn lines(input: &str) -> io::Result<Vec<Value>> {
    let mut reader = input.as_bytes();
    let mut buf = Vec::new();
    let mut out = Vec::new();
    while let Some(line) = read_line(&mut reader, &mut buf)? {
      out.push(serde_json::from_slice(line)?);
    }
    Ok(out)
  }

  #[test]
  fn splits_on_lf_and_strips_cr() -> io::Result<()> {
    assert_eq!(
      lines("{\"a\":1}\r\n{\"b\":2}\n{\"c\":3}")?,
      [json!({"a": 1}), json!({"b": 2}), json!({"c": 3})]
    );
    Ok(())
  }

  #[test]
  fn keeps_unicode_separators_inside_strings() -> io::Result<()> {
    assert_eq!(
      lines("{\"t\":\"a\u{2028}b\u{2029}c\"}\n")?,
      [json!({"t": "a\u{2028}b\u{2029}c"})]
    );
    Ok(())
  }

  #[test]
  fn writes_one_line_per_record() -> anyhow::Result<()> {
    let mut out = Vec::new();
    write(&mut out, &json!({"t": "a\nb\u{2028}"}))?;
    assert_eq!(String::from_utf8(out)?, "{\"t\":\"a\\nb\u{2028}\"}\n");
    Ok(())
  }
}
