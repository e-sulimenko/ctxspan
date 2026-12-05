use std::collections::HashSet;

use crate::ids::client_delegate;

const SCALARS: &[&str] = &[
  "String", "Int", "BigInt", "Float", "Decimal", "Boolean", "DateTime", "Json", "Bytes",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismaField {
  /// Name used by the client: `email`.
  pub name: String,
  /// Name in the database after `@map`: `email_address`.
  pub column: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrismaModel {
  pub name: String,
  pub client: String,
  pub schema: String,
  pub table: String,
  /// Database column names; the only source of `column:` nodes.
  pub columns: Vec<String>,
  /// Scalar/enum fields in model-body order (client name → column).
  pub fields: Vec<PrismaField>,
  /// Relation fields in model-body order: `(field, target model)`.
  pub relations: Vec<(String, String)>,
}

impl PrismaModel {
  /// `email` → `email_address`; `None` when the field is not scalar/enum (e.g. a relation).
  pub fn column_of(&self, field: &str) -> Option<&str> {
    self
      .fields
      .iter()
      .find(|f| f.name == field)
      .map(|f| f.column.as_str())
  }

  /// `posts` → `Post`; `None` when the field is not a relation.
  pub fn relation_target(&self, field: &str) -> Option<&str> {
    self
      .relations
      .iter()
      .find(|(name, _)| name == field)
      .map(|(_, target)| target.as_str())
  }
}

pub fn parse_schema(source: &str) -> Vec<PrismaModel> {
  let enums = parse_enum_names(source);
  let blocks = collect_blocks(source, "model");
  let models: HashSet<String> = blocks.iter().map(|(name, _)| name.clone()).collect();
  blocks
    .iter()
    .map(|(name, body)| parse_model_body(name, body, &enums, &models))
    .collect()
}

fn collect_blocks(source: &str, keyword: &str) -> Vec<(String, String)> {
  let mut blocks = Vec::new();
  let mut rest = source;
  while let Some((name, body, tail)) = next_block(rest, keyword) {
    blocks.push((name, body));
    rest = tail;
  }
  blocks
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

fn parse_model_body(
  name: &str,
  body: &str,
  enums: &HashSet<String>,
  models: &HashSet<String>,
) -> PrismaModel {
  let mut table = name.to_owned();
  let mut schema = "public".to_owned();
  let mut columns = Vec::new();
  let mut fields = Vec::new();
  let mut relations: Vec<(String, String)> = Vec::new();
  for raw in body.lines() {
    let line = strip_line_comment(raw).trim();
    if line.is_empty() {
      continue;
    }
    if line.starts_with("@@") {
      if let Some(lit) = map_literal(line, "@@map") {
        table = lit;
      }
      if let Some(lit) = map_literal(line, "@@schema") {
        schema = lit;
      }
      continue;
    }
    match classify_field(line, enums, models) {
      FieldClass::Column { field, column } => {
        if !columns.iter().any(|c| c == &column) {
          columns.push(column.clone());
        }
        fields.push(PrismaField {
          name: field,
          column,
        });
      }
      FieldClass::Relation { field, target } => {
        if !relations.iter().any(|(f, _)| f == &field) {
          relations.push((field, target));
        }
      }
      FieldClass::Skip => {}
    }
  }
  PrismaModel {
    client: client_delegate(name),
    name: name.to_owned(),
    schema,
    table,
    columns,
    fields,
    relations,
  }
}

enum FieldClass {
  Column { field: String, column: String },
  Relation { field: String, target: String },
  Skip,
}

/// One rule for every model line: scalar/enum type → column, model type → relation.
/// This is why the FK (`userId Int`) stays a column and `user User @relation(…)` does not.
fn classify_field(line: &str, enums: &HashSet<String>, models: &HashSet<String>) -> FieldClass {
  let Some((field, rest)) = split_ident(line) else {
    return FieldClass::Skip;
  };
  let rest = rest.trim_start();
  let Some((ty, attrs)) = split_ident(rest) else {
    return FieldClass::Skip;
  };
  if ty == "Unsupported" {
    return FieldClass::Skip;
  }
  let base = strip_type_suffixes(&ty);
  if SCALARS.contains(&base.as_str()) || enums.contains(&base) {
    let column = map_literal(attrs, "@map").unwrap_or_else(|| field.clone());
    return FieldClass::Column { field, column };
  }
  if models.contains(&base) {
    return FieldClass::Relation {
      field,
      target: base,
    };
  }
  FieldClass::Skip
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

/// Literal of the `@map("…")` / `@@map(name: "…")` attribute itself.
///
/// Scanning the whole attribute list for the first string literal is wrong for
/// `status String @default("active") @map("status_col")`: the column would become
/// `active`. Only the balanced arguments of the requested attribute are searched.
fn map_literal(text: &str, attribute: &str) -> Option<String> {
  let mut search = text;
  while let Some(idx) = search.find(attribute) {
    let preceded_by_at = idx > 0 && search.as_bytes()[idx - 1] == b'@';
    let rest = &search[idx + attribute.len()..];
    let call = rest.trim_start();
    if !preceded_by_at && call.starts_with('(') {
      if let Some(args) = call_args(call) {
        let arg = args.trim_start();
        let arg = arg
          .strip_prefix("name")
          .and_then(|after| after.trim_start().strip_prefix(':'))
          .map(str::trim_start)
          .unwrap_or(arg);
        if let Some(literal) = first_string_literal(arg) {
          return Some(literal);
        }
      }
    }
    search = rest;
  }
  None
}

/// Content inside the first balanced `(…)`, aware of quotes and escapes.
fn call_args(call: &str) -> Option<&str> {
  let bytes = call.as_bytes();
  if bytes.first() != Some(&b'(') {
    return None;
  }
  let mut depth = 0usize;
  let mut in_string = None;
  let mut i = 0;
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
    } else if b == b'(' {
      depth += 1;
    } else if b == b')' {
      depth -= 1;
      if depth == 0 {
        return Some(&call[1..i]);
      }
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

  #[test]
  fn fields_and_columns_agree() {
    let models = parse_schema(
      r#"
enum Role { USER ADMIN }
model User {
  id        Int      @id
  email     String   @map("email_address")
  name      String
  role      Role
  createdAt DateTime
  @@map("users")
}
"#,
    );
    let user = &models[0];
    let from_fields: Vec<&str> = user.fields.iter().map(|f| f.column.as_str()).collect();
    let columns: Vec<&str> = user.columns.iter().map(String::as_str).collect();
    assert_eq!(from_fields, columns);
    assert_eq!(
      from_fields,
      vec!["id", "email_address", "name", "role", "createdAt"]
    );
  }

  #[test]
  fn field_map_resolves_mapped_column() {
    let models = parse_schema(
      r#"
model User {
  email String @map("email_address")
  @@map("users")
}
"#,
    );
    let user = &models[0];
    assert_eq!(user.column_of("email"), Some("email_address"));
    assert_eq!(user.column_of("email_address"), None);
    assert_eq!(user.column_of("nope"), None);
  }

  #[test]
  fn relation_fields_are_not_columns() {
    let models = parse_schema(
      r#"
model User {
  id    Int    @id
  posts Post[]
  @@map("users")
}
model Post {
  id  Int  @id
  user User @relation(fields: [userId], references: [id])
  @@map("posts")
}
"#,
    );
    let user = &models[0];
    assert_eq!(user.column_of("posts"), None);
    assert_eq!(user.relation_target("posts"), Some("Post"));
    let post = &models[1];
    assert_eq!(post.column_of("user"), None);
    assert_eq!(post.relation_target("user"), Some("User"));
  }

  #[test]
  fn relation_target_survives_without_at_relation() {
    let models = parse_schema(
      r#"
model User {
  id    Int    @id
  posts Post[]
  @@map("users")
}
model Post {
  id Int @id
  @@map("posts")
}
"#,
    );
    assert_eq!(models[0].relation_target("posts"), Some("Post"));
    assert!(models[0].columns.iter().all(|c| c != "posts"));
  }

  #[test]
  fn enum_field_is_column_and_not_relation() {
    let models = parse_schema(
      r#"
enum Role { USER ADMIN }
model User {
  role Role
  @@map("users")
}
"#,
    );
    assert_eq!(models[0].column_of("role"), Some("role"));
    assert_eq!(models[0].relation_target("role"), None);
  }

  #[test]
  fn map_after_default_uses_map_literal() {
    let models = parse_schema(
      "model User {\n  status String @default(\"active\") @map(\"status_col\")\n  @@map(\"users\")\n}\n",
    );
    let user = &models[0];
    assert_eq!(user.column_of("status"), Some("status_col"));
    assert!(user.columns.contains(&"status_col".to_owned()));
    assert!(!user.columns.iter().any(|c| c == "active"));
  }

  #[test]
  fn map_before_default_uses_map_literal() {
    let models = parse_schema(
      "model User {\n  nick String @map(\"nick_name\") @default(\"anon\")\n  @@map(\"users\")\n}\n",
    );
    assert_eq!(models[0].column_of("nick"), Some("nick_name"));
    assert!(!models[0].columns.iter().any(|c| c == "anon"));
  }

  #[test]
  fn map_with_name_argument_and_whitespace() {
    let models = parse_schema(
      "model User {\n  email String @map(name: \"email_address\")\n  name String @map ( \"full_name\" )\n  @@map(\"users\")\n}\n",
    );
    assert_eq!(models[0].column_of("email"), Some("email_address"));
    assert_eq!(models[0].column_of("name"), Some("full_name"));
  }

  #[test]
  fn block_map_after_index_uses_map_literal() {
    let models = parse_schema(
      "model User {\n  id Int @id\n  @@index([id])\n  @@map(\"users\")\n}\nmodel Post {\n  id Int @id\n  @@index([id]) @@map(\"posts\")\n}\n",
    );
    assert_eq!(models[0].table, "users");
    assert_eq!(models[1].table, "posts");
  }

  #[test]
  fn no_map_uses_field_name() {
    let models = parse_schema(
      "model User {\n  email String @unique @default(\"a@b.c\")\n  @@map(\"users\")\n}\n",
    );
    assert_eq!(models[0].column_of("email"), Some("email"));
    assert!(!models[0].columns.iter().any(|c| c == "a@b.c"));
  }

  #[test]
  fn map_literal_handles_escaped_quote() {
    let models = parse_schema("model User {\n  x String @map(\"a\\\"b\")\n  @@map(\"users\")\n}\n");
    assert_eq!(models[0].column_of("x"), Some("a\\\"b"));
  }
}
