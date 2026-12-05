//! JSONC-aware splice editor.
//!
//! One writer for both `Json` and `Jsonc` host files. We splice text instead of
//! re-serializing it, so comments, indentation, key order and every key outside
//! `key_path` survive untouched.

use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub enum EditError {
  NotJson,
  NotObject,
  KeyIsNotObject(&'static str),
}

struct Site<'a> {
  keys: &'a [&'static str],
  opens: Vec<Option<usize>>,
  closes: Vec<Option<usize>>,
  bad: Option<&'static str>,
  start: Option<usize>,
  end: Option<usize>,
}

impl<'a> Site<'a> {
  fn new(keys: &'a [&'static str]) -> Self {
    Self {
      keys,
      opens: vec![None; keys.len()],
      closes: vec![None; keys.len()],
      bad: None,
      start: None,
      end: None,
    }
  }

  /// Number of leading keys of `keys` the path matches.
  fn matched(&self, path: &[String]) -> Option<usize> {
    let mut matched = 0;
    for (got, want) in path.iter().zip(self.keys) {
      if got != want {
        break;
      }
      matched += 1;
    }
    if matched == 0 {
      None
    } else {
      Some(matched)
    }
  }

  fn is_prefix(&self, path: &[String]) -> bool {
    self.matched(path) == Some(path.len()) && path.len() <= self.keys.len()
  }

  fn is_target(&self, path: &[String]) -> bool {
    path.len() == self.keys.len() && self.is_prefix(path)
  }

  fn record_open(&mut self, path: &[String], open: usize) {
    if self.is_prefix(path) {
      self.opens[path.len() - 1] = Some(open);
    }
  }

  fn record_close(&mut self, path: &[String], close: usize) {
    if self.is_prefix(path) {
      self.closes[path.len() - 1] = Some(close);
    }
  }

  fn record_bad(&mut self, path: &[String]) {
    if self.is_prefix(path) && self.bad.is_none() {
      self.bad = Some(self.keys[path.len() - 1]);
    }
  }
}

/// Insert or replace `value` at `key_path`. All parents must be objects.
/// Preserves comments, indentation, key order and every sibling key.
pub fn upsert(text: &str, key_path: &[&'static str], value: &Value) -> Result<String, EditError> {
  let (root_open, root_close, site) = parse_document(text, key_path)?;
  if let Some(key) = site.bad {
    return Err(EditError::KeyIsNotObject(key));
  }
  let serialized = serde_json::to_string(value).map_err(|_| EditError::NotJson)?;
  if let (Some(from), Some(to)) = (site.start, site.end) {
    return Ok(format!("{}{serialized}{}", &text[..from], &text[to..]));
  }

  // Deepest existing object on the key path wins; otherwise build from the root.
  for depth in (0..key_path.len()).rev() {
    let (open, close) = if depth == 0 {
      (root_open, root_close)
    } else {
      match (site.opens[depth - 1], site.closes[depth - 1]) {
        (Some(open), Some(close)) => (open, close),
        _ => continue,
      }
    };
    let mut nested = value.clone();
    for key in key_path[depth + 1..].iter().rev() {
      let mut object = serde_json::Map::new();
      object.insert((*key).to_string(), nested);
      nested = Value::Object(object);
    }
    let key_json = serde_json::to_string(key_path[depth]).map_err(|_| EditError::NotJson)?;
    let nested_json = serde_json::to_string(&nested).map_err(|_| EditError::NotJson)?;
    return Ok(insert_property(
      text,
      open,
      close,
      &format!("{key_json}: {nested_json}"),
    ));
  }
  Err(EditError::NotObject)
}

/// Read `key_path` without modifying the text. `Ok(None)` means the key is absent.
pub fn extract(text: &str, key_path: &[&'static str]) -> Result<Option<Value>, EditError> {
  let (_, _, site) = parse_document(text, key_path)?;
  match (site.start, site.end) {
    (Some(from), Some(to)) => serde_json::from_str(&text[from..to])
      .map(Some)
      .map_err(|_| EditError::NotJson),
    _ => Ok(None),
  }
}

fn parse_document<'a>(
  text: &str,
  key_path: &'a [&'static str],
) -> Result<(usize, usize, Site<'a>), EditError> {
  let bytes = text.as_bytes();
  let start = skip_ignored(bytes, 0);
  if start >= bytes.len() || bytes[start] != b'{' {
    return Err(EditError::NotJson);
  }
  let mut site = Site::new(key_path);
  let end = parse_object(bytes, start, &[], &mut site).map_err(|_| EditError::NotJson)?;
  let after = skip_ignored(bytes, end);
  if after != bytes.len() {
    return Err(EditError::NotJson);
  }
  Ok((start, end - 1, site))
}

fn insert_property(text: &str, open: usize, close: usize, property: &str) -> String {
  let indent = line_indent(text, close);
  let body = &text[open + 1..close];
  let empty = skip_ignored(body.as_bytes(), 0) == body.len();
  let insertion = if empty {
    format!("\n{indent}  {property}\n{indent}")
  } else {
    format!("\n{indent}  {property},")
  };
  format!("{}{insertion}{}", &text[..open + 1], &text[open + 1..])
}

fn line_indent(text: &str, index: usize) -> String {
  let line_start = text[..index].rfind('\n').map(|pos| pos + 1).unwrap_or(0);
  text[line_start..index]
    .chars()
    .take_while(|ch| *ch == ' ' || *ch == '\t')
    .collect()
}

fn parse_object(
  bytes: &[u8],
  open: usize,
  path: &[String],
  site: &mut Site<'_>,
) -> anyhow::Result<usize> {
  site.record_open(path, open);
  let mut index = open + 1;
  loop {
    index = skip_ignored(bytes, index);
    if index >= bytes.len() {
      anyhow::bail!("unclosed object");
    }
    if bytes[index] == b'}' {
      site.record_close(path, index);
      return Ok(index + 1);
    }
    if bytes[index] != b'"' {
      anyhow::bail!("expected key");
    }
    let (key, after_key) = parse_string(bytes, index)?;
    index = skip_ignored(bytes, after_key);
    if index >= bytes.len() || bytes[index] != b':' {
      anyhow::bail!("expected colon");
    }
    index = skip_ignored(bytes, index + 1);
    let mut child = path.to_vec();
    child.push(key);
    let is_prefix = site.is_prefix(&child);
    let is_target = site.is_target(&child);
    if is_prefix && !is_target && bytes.get(index) != Some(&b'{') {
      site.record_bad(&child);
    }
    if is_target {
      site.start = Some(index);
    }
    index = parse_value(bytes, index, &child, site)?;
    if is_target {
      site.end = Some(index);
    }
    index = skip_ignored(bytes, index);
    if index < bytes.len() && bytes[index] == b',' {
      index += 1;
    }
  }
}

fn parse_value(
  bytes: &[u8],
  index: usize,
  path: &[String],
  site: &mut Site<'_>,
) -> anyhow::Result<usize> {
  if index >= bytes.len() {
    anyhow::bail!("expected value");
  }
  match bytes[index] {
    b'{' => parse_object(bytes, index, path, site),
    b'[' => parse_array(bytes, index),
    b'"' => Ok(parse_string(bytes, index)?.1),
    _ => {
      let mut end = index;
      while end < bytes.len()
        && !matches!(
          bytes[end],
          b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t' | b'/'
        )
      {
        end += 1;
      }
      if end == index {
        anyhow::bail!("expected value");
      }
      Ok(end)
    }
  }
}

fn parse_array(bytes: &[u8], open: usize) -> anyhow::Result<usize> {
  let mut index = open + 1;
  loop {
    index = skip_ignored(bytes, index);
    if index >= bytes.len() {
      anyhow::bail!("unclosed array");
    }
    if bytes[index] == b']' {
      return Ok(index + 1);
    }
    index = parse_value(bytes, index, &[], &mut Site::new(&[]))?;
    index = skip_ignored(bytes, index);
    if index < bytes.len() && bytes[index] == b',' {
      index += 1;
    }
  }
}

fn parse_string(bytes: &[u8], start: usize) -> anyhow::Result<(String, usize)> {
  let mut index = start + 1;
  let mut raw = Vec::new();
  while index < bytes.len() {
    match bytes[index] {
      b'\\' => {
        index += 1;
        if index >= bytes.len() {
          anyhow::bail!("truncated escape");
        }
        raw.push(bytes[index]);
        index += 1;
      }
      b'"' => {
        let text = String::from_utf8_lossy(&raw).into_owned();
        return Ok((text, index + 1));
      }
      byte => {
        raw.push(byte);
        index += 1;
      }
    }
  }
  anyhow::bail!("unterminated string")
}

fn skip_ignored(bytes: &[u8], mut index: usize) -> usize {
  loop {
    if index >= bytes.len() {
      return index;
    }
    match bytes[index] {
      b' ' | b'\t' | b'\n' | b'\r' => index += 1,
      b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'/' => {
        index += 2;
        while index < bytes.len() && bytes[index] != b'\n' {
          index += 1;
        }
      }
      b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'*' => {
        index += 2;
        while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
          index += 1;
        }
        index = (index + 2).min(bytes.len());
      }
      _ => return index,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn server() -> Value {
    json!({
      "type": "local",
      "command": ["/home/user/.local/bin/ctxspan", "serve"],
      "protocol": "legacy",
      "codemode": false
    })
  }

  fn key_path() -> &'static [&'static str] {
    &["mcp", "servers", "ctxspan"]
  }

  fn ctxspan_command(text: &str) -> String {
    let value = extract(text, key_path()).unwrap().unwrap();
    value["command"][0].as_str().unwrap().to_string()
  }

  #[test]
  fn jsonc_keeps_comments_and_gains_the_server() {
    let text = "{\n  // model\n  \"model\": \"anthropic/claude\",\n  \"mcp\": { \"servers\": { \"other\": { \"type\": \"local\" } } }\n}\n";
    let next = upsert(text, key_path(), &server()).unwrap();
    assert!(next.contains("// model"));
    assert!(next.contains("\"other\""));
    assert_eq!(ctxspan_command(&next), "/home/user/.local/bin/ctxspan");
  }

  #[test]
  fn jsonc_replaces_an_existing_ctxspan_server() {
    let text = "{ \"mcp\": { \"servers\": { \"ctxspan\": { \"command\": [\"old\"] } } } }\n";
    let next = upsert(text, key_path(), &server()).unwrap();
    assert_eq!(ctxspan_command(&next), "/home/user/.local/bin/ctxspan");
    assert!(!next.contains("\"old\""));
  }

  #[test]
  fn jsonc_inserts_into_an_empty_mcp_object() {
    let text = "{ /* keep */ \"mcp\": {} }\n";
    let next = upsert(text, key_path(), &server()).unwrap();
    assert!(next.contains("/* keep */"));
    assert_eq!(ctxspan_command(&next), "/home/user/.local/bin/ctxspan");
  }

  #[test]
  fn a_non_object_mcp_is_left_unread() {
    let text = "{ \"mcp\": [] }\n";
    assert!(matches!(
      upsert(text, key_path(), &server()),
      Err(EditError::KeyIsNotObject("mcp"))
    ));
  }

  #[test]
  fn upsert_keeps_siblings_for_a_claude_style_document() {
    let text = "{\n  \"mcpServers\": {\n    \"other\": { \"command\": \"other\" }\n  }\n}\n";
    let next = upsert(
      text,
      &["mcpServers", "ctxspan"],
      &json!({"type": "stdio", "command": "/bin/ctxspan", "args": ["serve"]}),
    )
    .unwrap();
    assert!(next.contains("\"other\""));
    assert!(next.contains("\"ctxspan\""));
    assert!(next.ends_with("}\n"));
  }

  #[test]
  fn upsert_twice_is_byte_identical() {
    let text = "{ \"mcp\": { \"servers\": {} } }\n";
    let once = upsert(text, key_path(), &server()).unwrap();
    let twice = upsert(&once, key_path(), &server()).unwrap();
    assert_eq!(once, twice);
  }

  #[test]
  fn a_non_object_servers_is_rejected() {
    let text = "{ \"mcpServers\": [] }\n";
    assert!(matches!(
      upsert(text, &["mcpServers", "ctxspan"], &server()),
      Err(EditError::KeyIsNotObject("mcpServers"))
    ));
  }

  #[test]
  fn tab_indentation_is_reused() {
    let text = "{\n\t\"mcp\": {\n\t\t\"servers\": {}\n\t}\n}\n";
    let next = upsert(text, key_path(), &server()).unwrap();
    assert!(next.contains("\n\t\t  \"ctxspan\":"), "{next}");
  }

  #[test]
  fn extract_reads_and_reports_absent_for_four_key_paths() {
    let paths: [&[&str]; 4] = [
      &["mcp", "servers", "ctxspan"],
      &["mcpServers", "ctxspan"],
      &["servers", "ctxspan"],
      &["other", "ctxspan"],
    ];
    for path in paths {
      let mut value = json!({"command": "/bin/ctxspan"});
      for key in path.iter().rev() {
        let mut object = serde_json::Map::new();
        object.insert((*key).to_string(), value);
        value = Value::Object(object);
      }
      let text = value.to_string();
      let found = extract(&text, path).unwrap().unwrap();
      assert_eq!(found["command"], "/bin/ctxspan");
      assert!(extract(&text, &[path[0], "missing"]).unwrap().is_none());
    }
  }
}
