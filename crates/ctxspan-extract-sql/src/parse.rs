use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableColumns {
  pub schema: String,
  pub name: String,
  pub columns: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedSql {
  pub tables: HashMap<(String, String), Vec<String>>,
}

pub fn parse_sql_file(content: &str) -> ParsedSql {
  let normalized = strip_comments(content);
  let mut out = ParsedSql::default();

  for statement in split_statements(&normalized) {
    let upper = statement.to_uppercase();
    if upper.contains("CREATE TABLE") {
      // ClickHouse ENGINE = *MergeTree* is not PostgreSQL (ADR-025).
      if is_clickhouse_table_ddl(&upper) {
        continue;
      }
      if let Some(table) = parse_create_table(&statement) {
        merge_table(&mut out.tables, table);
      }
    } else if upper.contains("ALTER TABLE") && upper.contains("ADD COLUMN") {
      if let Some((schema, table, column)) = parse_alter_add_column(&statement) {
        let key = (schema, table);
        out.tables.entry(key).or_default().push(column);
      }
    }
  }

  out
}

fn merge_table(tables: &mut HashMap<(String, String), Vec<String>>, table: TableColumns) {
  let key = (table.schema, table.name);
  let entry = tables.entry(key).or_default();
  for col in table.columns {
    if !entry.contains(&col) {
      entry.push(col);
    }
  }
}

fn strip_comments(content: &str) -> String {
  let mut out = String::new();
  let mut chars = content.chars().peekable();
  while let Some(c) = chars.next() {
    if c == '-' && chars.peek() == Some(&'-') || c == '#' {
      if c == '-' {
        chars.next();
      }
      while let Some(ch) = chars.next() {
        if ch == '\n' {
          out.push('\n');
          break;
        }
      }
    } else if c == '/' && chars.peek() == Some(&'*') {
      chars.next();
      while let Some(ch) = chars.next() {
        if ch == '*' && chars.peek() == Some(&'/') {
          chars.next();
          break;
        }
      }
    } else {
      out.push(c);
    }
  }
  out
}

fn split_statements(content: &str) -> Vec<String> {
  content
    .split(';')
    .map(|s| s.trim())
    .filter(|s| !s.is_empty())
    .map(|s| s.to_owned())
    .collect()
}

fn parse_qualified_name(raw: &str) -> (String, String) {
  let raw = raw.trim().trim_matches('"');
  if let Some((schema, table)) = raw.split_once('.') {
    (
      schema.trim().trim_matches('"').to_owned(),
      table.trim().trim_matches('"').to_owned(),
    )
  } else {
    ("public".to_owned(), raw.to_owned())
  }
}

fn is_clickhouse_table_ddl(upper: &str) -> bool {
  upper.contains("MERGETREE")
}

fn parse_create_table(statement: &str) -> Option<TableColumns> {
  let create_idx = ctxspan_core::find_ascii_ignore_case(statement, "CREATE TABLE")?;
  let mut rest = statement[create_idx + "CREATE TABLE".len()..].trim_start();

  if let Some(after) = ctxspan_core::strip_ascii_ignore_case(rest, "IF NOT EXISTS") {
    rest = after.trim_start();
  }

  let open_paren = rest.find('(')?;
  let qualified = rest[..open_paren].trim();
  let (schema, name) = parse_qualified_name(qualified);

  let close_paren = rest.rfind(')')?;
  let body = rest[open_paren + 1..close_paren].trim();
  let columns = parse_column_list(body);

  if columns.is_empty() {
    return None;
  }

  Some(TableColumns {
    schema,
    name,
    columns,
  })
}

fn parse_column_list(body: &str) -> Vec<String> {
  let mut columns = Vec::new();
  for part in split_top_level_commas(body) {
    let part = part.trim();
    if part.is_empty() {
      continue;
    }
    let upper = part.to_uppercase();
    if upper.starts_with("PRIMARY KEY")
      || upper.starts_with("UNIQUE ")
      || upper.starts_with("CONSTRAINT ")
      || upper.starts_with("FOREIGN KEY")
      || upper.starts_with("CHECK ")
    {
      continue;
    }
    let name = part
      .split_whitespace()
      .next()
      .unwrap_or("")
      .trim_matches('"')
      .trim_matches('`');
    if !name.is_empty() {
      columns.push(name.to_owned());
    }
  }
  columns
}

fn split_top_level_commas(input: &str) -> Vec<String> {
  let mut parts = Vec::new();
  let mut current = String::new();
  let mut depth: i32 = 0;
  for ch in input.chars() {
    match ch {
      '(' => {
        depth += 1;
        current.push(ch);
      }
      ')' => {
        depth = depth.saturating_sub(1);
        current.push(ch);
      }
      ',' if depth == 0 => {
        parts.push(current.clone());
        current.clear();
      }
      _ => current.push(ch),
    }
  }
  if !current.trim().is_empty() {
    parts.push(current);
  }
  parts
}

fn parse_alter_add_column(statement: &str) -> Option<(String, String, String)> {
  let alter_idx = ctxspan_core::find_ascii_ignore_case(statement, "ALTER TABLE")?;
  let rest = statement[alter_idx + "ALTER TABLE".len()..].trim_start();

  let add_idx = ctxspan_core::find_ascii_ignore_case(rest, "ADD COLUMN")?;
  let qualified = rest[..add_idx].trim();
  let after_add = rest[add_idx + "ADD COLUMN".len()..].trim();

  let column = after_add
    .split_whitespace()
    .next()
    .unwrap_or("")
    .trim_matches('"')
    .trim_matches('`');
  if column.is_empty() {
    return None;
  }

  let (schema, table) = parse_qualified_name(qualified);
  Some((schema, table, column.to_owned()))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parse_create_after_hash_comment() {
    let sql = "# Журнал\nCREATE TABLE users (user_id UUID);";
    let parsed = parse_sql_file(sql);
    let cols = parsed
      .tables
      .get(&(String::from("public"), String::from("users")))
      .unwrap();
    assert_eq!(cols, &["user_id"]);
  }

  #[test]
  fn parse_create_table_public_schema() {
    let sql = "CREATE TABLE users (user_id UUID, email TEXT);";
    let parsed = parse_sql_file(sql);
    let cols = parsed
      .tables
      .get(&(String::from("public"), String::from("users")))
      .unwrap();
    assert_eq!(cols, &["user_id", "email"]);
  }

  #[test]
  fn parse_create_table_explicit_schema() {
    let sql = "CREATE TABLE IF NOT EXISTS public.users (user_id UUID PRIMARY KEY);";
    let parsed = parse_sql_file(sql);
    let cols = parsed
      .tables
      .get(&(String::from("public"), String::from("users")))
      .unwrap();
    assert_eq!(cols, &["user_id"]);
  }

  #[test]
  fn parse_alter_add_column() {
    let sql = "ALTER TABLE public.users ADD COLUMN nickname TEXT;";
    let parsed = parse_sql_file(sql);
    let cols = parsed
      .tables
      .get(&(String::from("public"), String::from("users")))
      .unwrap();
    assert_eq!(cols, &["nickname"]);
  }

  #[test]
  fn skips_clickhouse_mergetree() {
    let sql = "
      CREATE TABLE analytics.events
      (
          user_id UInt64,
          event String
      )
      ENGINE = MergeTree()
      ORDER BY user_id;
    ";
    let parsed = parse_sql_file(sql);
    assert!(parsed.tables.is_empty());
  }

  #[test]
  fn merge_create_and_alter() {
    let sql = "
      CREATE TABLE users (user_id UUID);
      ALTER TABLE users ADD COLUMN email TEXT;
    ";
    let parsed = parse_sql_file(sql);
    let cols = parsed
      .tables
      .get(&(String::from("public"), String::from("users")))
      .unwrap();
    assert_eq!(cols, &["user_id", "email"]);
  }
}
