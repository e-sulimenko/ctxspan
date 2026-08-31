use std::collections::HashSet;

use crate::ids::client_delegate;

const SCALARS: &[&str] = &[
  "String", "Int", "BigInt", "Float", "Decimal", "Boolean", "DateTime", "Json", "Bytes",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismaModel {
  pub name: String,
  pub client: String,
  pub schema: String,
  pub table: String,
  pub columns: Vec<String>,
}

pub fn parse_schema(source: &str) -> Vec<PrismaModel> {
  let enums = parse_enum_names(source);
  let mut models = Vec::new();
  let mut rest = source;
  while let Some((name, body, tail)) = next_block(rest, "model") {
    models.push(parse_model_body(&name, &body, &enums));
    rest = tail;
  }
  models
}

fn parse_enum_names(source: &str) -> HashSet<String> {
  let mut names = HashSet::new();
  let mut rest = source;
  while let Some((name, _body, tail)) = next_block(rest, "enum") {
    names.insert(name);
    rest = tail;
  }
  names
}

fn parse_model_body(name: &str, body: &str, enums: &HashSet<String>) -> PrismaModel {
  let mut table = name.to_owned();
  let mut schema = "public".to_owned();
  let mut columns = Vec::new();
  for raw in body.lines() {
    let line = strip_line_comment(raw).trim();
    if line.is_empty() {
      continue;
    }
    if let Some(rest) = line.strip_prefix("@@map") {
      if let Some(lit) = first_string_literal(rest) {
        table = lit;
      }
      continue;
    }
    if let Some(rest) = line.strip_prefix("@@schema") {
      if let Some(lit) = first_string_literal(rest) {
        schema = lit;
      }
      continue;
    }
    if line.starts_with("@@") {
      continue;
    }
    if line.contains("@relation") {
      continue;
    }
    if let Some((field, col)) = field_column(line, enums) {
      let _ = field;
      if !columns.iter().any(|c| c == &col) {
        columns.push(col);
      }
    }
  }
  PrismaModel {
    client: client_delegate(name),
    name: name.to_owned(),
    schema,
    table,
    columns,
  }
}

fn field_column(line: &str, enums: &HashSet<String>) -> Option<(String, String)> {
  let (field, rest) = split_ident(line)?;
  let rest = rest.trim_start();
  let (ty, attrs) = split_ident(rest)?;
  if ty == "Unsupported" {
    return None;
  }
  let base = strip_type_suffixes(&ty);
  if !SCALARS.contains(&base.as_str()) && !enums.contains(&base) {
    return None;
  }
  let column = first_string_literal(attrs)
    .filter(|_| attrs.contains("@map"))
    .unwrap_or_else(|| field.clone());
  Some((field, column))
}

fn strip_type_suffixes(ty: &str) -> String {
  let mut s = ty.to_owned();
  loop {
    let next = s.trim_end_matches('?').trim_end_matches("[]").to_owned();
    if next == s {
      return s;
    }
    s = next;
  }
}

fn split_ident(s: &str) -> Option<(String, &str)> {
  let s = s.trim_start();
  let mut chars = s.char_indices();
  let (start, first) = chars.next()?;
  if !first.is_ascii_alphabetic() && first != '_' {
    return None;
  }
  let mut end = start + first.len_utf8();
  for (i, c) in chars {
    if c.is_ascii_alphanumeric() || c == '_' {
      end = i + c.len_utf8();
    } else {
      break;
    }
  }
  Some((s[..end].to_owned(), &s[end..]))
}

fn first_string_literal(s: &str) -> Option<String> {
  let bytes = s.as_bytes();
  let mut i = 0;
  while i < bytes.len() {
    let b = bytes[i];
    if b == b'"' || b == b'\'' {
      let quote = b;
      i += 1;
      let start = i;
      while i < bytes.len() && bytes[i] != quote {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
          i += 2;
        } else {
          i += 1;
        }
      }
      if i < bytes.len() {
        return Some(s[start..i].to_owned());
      }
      return None;
    }
    i += 1;
  }
  None
}

fn strip_line_comment(line: &str) -> &str {
  let bytes = line.as_bytes();
  let mut i = 0;
  let mut in_string = None;
  while i + 1 < bytes.len() {
    let b = bytes[i];
    if let Some(q) = in_string {
      if b == b'\\' {
        i += 2;
        continue;
      }
      if b == q {
        in_string = None;
      }
      i += 1;
      continue;
    }
    if b == b'"' || b == b'\'' {
      in_string = Some(b);
      i += 1;
      continue;
    }
    if b == b'/' && bytes[i + 1] == b'/' {
      return &line[..i];
    }
    i += 1;
  }
  line
}

/// Next `keyword Name { body }` block; returns (name, body, rest_after_block).
fn next_block<'a>(source: &'a str, keyword: &str) -> Option<(String, String, &'a str)> {
  let mut i = 0;
  while i < source.len() {
    if let Some(after_kw) = match_keyword_at(source, i, keyword) {
      let trimmed = source[after_kw..].trim_start();
      let name_start = after_kw + (source[after_kw..].len() - trimmed.len());
      let (name, _) = split_ident(&source[name_start..])?;
      let after_ident = name_start + name.len();
      let to_brace = source[after_ident..].trim_start();
      let abs_brace = after_ident + (source[after_ident..].len() - to_brace.len());
      if !source.as_bytes().get(abs_brace).is_some_and(|b| *b == b'{') {
        i += 1;
        continue;
      }
      let (body, end) = balanced_brace_body(source, abs_brace)?;
      return Some((name, body, &source[end..]));
    }
    i += 1;
  }
  None
}

fn match_keyword_at(source: &str, i: usize, keyword: &str) -> Option<usize> {
  if !source.is_char_boundary(i) {
    return None;
  }
  if i > 0 {
    let prev = source[..i].chars().next_back()?;
    if prev.is_ascii_alphanumeric() || prev == '_' {
      return None;
    }
  }
  if !source[i..].starts_with(keyword) {
    return None;
  }
  let end = i + keyword.len();
  if !source.is_char_boundary(end) {
    return None;
  }
  let next = source[end..].chars().next()?;
  if next.is_ascii_alphanumeric() || next == '_' {
    return None;
  }
  Some(end)
}

fn balanced_brace_body(source: &str, open_idx: usize) -> Option<(String, usize)> {
  let bytes = source.as_bytes();
  if open_idx >= bytes.len() || bytes[open_idx] != b'{' {
    return None;
  }
  let mut depth = 0;
  let mut i = open_idx;
  let mut in_string = None;
  while i < bytes.len() {
    let b = bytes[i];
    if let Some(q) = in_string {
      if b == b'\\' {
        i += 2;
        continue;
      }
      if b == q {
        in_string = None;
      }
      i += 1;
      continue;
    }
    if b == b'"' || b == b'\'' {
      in_string = Some(b);
      i += 1;
      continue;
    }
    if b == b'{' {
      depth += 1;
    } else if b == b'}' {
      depth -= 1;
      if depth == 0 {
        let body = source[open_idx + 1..i].to_owned();
        return Some((body, i + 1));
      }
    }
    i += 1;
  }
  None
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn map_and_columns() {
    let models = parse_schema(
      r#"
model User {
  id    Int    @id
  email String
  posts Post[]
  @@map("users")
}

model Post {
  id     Int
  title  String
  user   User @relation(fields: [userId], references: [id])
  userId Int
  @@map("posts")
}
"#,
    );
    let user = models.iter().find(|m| m.name == "User").unwrap();
    assert_eq!(user.table, "users");
    assert_eq!(user.schema, "public");
    assert_eq!(user.client, "user");
    assert!(user.columns.contains(&"id".to_owned()));
    assert!(user.columns.contains(&"email".to_owned()));
    assert!(!user.columns.iter().any(|c| c == "posts"));

    let post = models.iter().find(|m| m.name == "Post").unwrap();
    assert!(post.columns.contains(&"userId".to_owned()));
    assert!(!post.columns.iter().any(|c| c == "user"));
  }

  #[test]
  fn no_map_keeps_model_name() {
    let models = parse_schema("model User { id Int @id }\n");
    assert_eq!(models[0].table, "User");
    assert_eq!(models[0].client, "user");
  }

  #[test]
  fn schema_and_field_map() {
    let models = parse_schema(
      r#"
model Event {
  id Int @id
  name String @map("event_name")
  @@schema("analytics")
  @@map("events")
}
"#,
    );
    assert_eq!(models[0].schema, "analytics");
    assert_eq!(models[0].table, "events");
    assert!(models[0].columns.contains(&"event_name".to_owned()));
    assert!(!models[0].columns.iter().any(|c| c == "name"));
  }

  #[test]
  fn enum_field_is_column() {
    let models = parse_schema(
      r#"
enum Role { USER ADMIN }
model User {
  id Int @id
  role Role
  @@map("users")
}
"#,
    );
    assert!(models[0].columns.contains(&"role".to_owned()));
  }

  #[test]
  fn comment_with_multibyte_dash_does_not_panic() {
    let models = parse_schema(
      "// note — em dash in comment\nmodel User {\n  id Int @id\n  @@map(\"users\")\n}\n",
    );
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].table, "users");
  }

  #[test]
  fn skips_ident_map() {
    let models = parse_schema("model User { id Int @id @@map(dynamic) }\n");
    assert_eq!(models[0].table, "User");
  }
}
