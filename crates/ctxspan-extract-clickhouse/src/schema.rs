use crate::ids::parse_qualified;
use crate::query::{parse_ch_query, QueryAccess};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChTable {
  pub db: String,
  pub name: String,
  pub columns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChMv {
  pub db: String,
  pub name: String,
  pub dest: Option<(String, String)>,
  pub sources: Vec<QueryAccess>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedChSql {
  pub tables: Vec<ChTable>,
  pub views: Vec<ChMv>,
}

pub fn parse_ch_sql(content: &str) -> ParsedChSql {
  let normalized = strip_comments(content);
  let mut out = ParsedChSql::default();
  for statement in split_statements(&normalized) {
    let upper = statement.to_uppercase();
    if upper.contains("CREATE MATERIALIZED VIEW") {
      if let Some(mv) = parse_materialized_view(&statement) {
        out.views.push(mv);
      }
    } else if upper.contains("CREATE TABLE") && is_clickhouse_table(&upper) {
      if let Some(table) = parse_create_table(&statement) {
        out.tables.push(table);
      }
    }
  }
  out
}

fn is_clickhouse_table(upper: &str) -> bool {
  upper.contains("MERGETREE")
    || upper.contains("ENGINE = MEMORY")
    || upper.contains("ENGINE = LOG")
    || upper.contains("ENGINE = TINYLOG")
    || upper.contains("ENGINE = STRIPELOG")
    || upper.contains("ENGINE = KAFKA")
    || upper.contains("ENGINE = NULL")
    || upper.contains("ENGINE = DISTRIBUTED")
}

fn parse_create_table(statement: &str) -> Option<ChTable> {
  let create_idx = ctxspan_core::find_ascii_ignore_case(statement, "CREATE TABLE")?;
  let mut rest = statement[create_idx + "CREATE TABLE".len()..].trim_start();
  rest = skip_if_not_exists(rest);

  let open_paren = rest.find('(')?;
  let qualified = rest[..open_paren].trim();
  let (db, name) = parse_qualified(qualified)?;
  let close_paren = matching_paren(rest, open_paren)?;
  let body = rest[open_paren + 1..close_paren].trim();
  let columns = parse_column_list(body);
  if columns.is_empty() {
    return None;
  }
  Some(ChTable { db, name, columns })
}

fn parse_materialized_view(statement: &str) -> Option<ChMv> {
  let idx = ctxspan_core::find_ascii_ignore_case(statement, "CREATE MATERIALIZED VIEW")?;
  let mut rest = statement[idx + "CREATE MATERIALIZED VIEW".len()..].trim_start();
  rest = skip_if_not_exists(rest);

  let name_end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
  let (db, name) = parse_qualified(rest[..name_end].trim())?;
  let after_name = rest[name_end..].trim_start();

  let dest = if let Some(after_to) = after_name.strip_prefix("TO ").or_else(|| {
    after_name
      .strip_prefix("to ")
      .or_else(|| after_name.strip_prefix("To "))
  }) {
    let after_to = after_to.trim_start();
    let dest_end = after_to
      .find(|c: char| c.is_whitespace())
      .unwrap_or(after_to.len());
    parse_qualified(after_to[..dest_end].trim())
  } else {
    None
  };

  let as_idx = find_as_select(statement)?;
  let select_sql = statement[as_idx..].trim();
  let sources = parse_ch_query(select_sql);

  Some(ChMv {
    db,
    name,
    dest,
    sources,
  })
}

fn skip_if_not_exists(rest: &str) -> &str {
  ctxspan_core::strip_ascii_ignore_case(rest, "IF NOT EXISTS")
    .map(str::trim_start)
    .unwrap_or(rest)
}

fn find_as_select(statement: &str) -> Option<usize> {
  let mut start = 0;
  while start < statement.len() {
    let Some(rel) = ctxspan_core::find_ascii_ignore_case(&statement[start..], "AS SELECT") else {
      return None;
    };
    let abs = start + rel;
    let prev_ok = abs == 0
      || statement[..abs]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_whitespace());
    if prev_ok {
      return Some(abs);
    }
    let step = statement[abs..]
      .chars()
      .next()
      .map(|c| c.len_utf8())
      .unwrap_or(1);
    start = abs + step;
  }
  None
}

fn matching_paren(s: &str, open_idx: usize) -> Option<usize> {
  let mut depth = 0i32;
  for (i, ch) in s[open_idx..].char_indices() {
    match ch {
      '(' => depth += 1,
      ')' => {
        depth -= 1;
        if depth == 0 {
          return Some(open_idx + i);
        }
      }
      _ => {}
    }
  }
  None
}

fn parse_column_list(body: &str) -> Vec<String> {
  let mut columns = Vec::new();
  for part in split_top_level_commas(body) {
    let part = part.trim();
    if part.is_empty() {
      continue;
    }
    let upper = part.to_uppercase();
    if upper.starts_with("INDEX ")
      || upper.starts_with("CONSTRAINT ")
      || upper.starts_with("PRIMARY KEY")
      || upper.starts_with("PROJECTION ")
      || upper.starts_with("FOREIGN KEY")
      || upper.starts_with("UNIQUE ")
      || upper.starts_with("CHECK ")
    {
      continue;
    }
    let name = part
      .split_whitespace()
      .next()
      .unwrap_or("")
      .trim_matches('`')
      .trim_matches('"');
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
        parts.push(std::mem::take(&mut current));
      }
      _ => current.push(ch),
    }
  }
  if !current.trim().is_empty() {
    parts.push(current);
  }
  parts
}

fn split_statements(content: &str) -> Vec<String> {
  content
    .split(';')
    .map(|s| s.trim())
    .filter(|s| !s.is_empty())
    .map(|s| s.to_owned())
    .collect()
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parse_mergetree_and_mv() {
    let sql = r#"
CREATE TABLE IF NOT EXISTS analytics.events
(
    user_id UInt64,
    event String,
    ts DateTime
)
ENGINE = MergeTree()
ORDER BY (user_id, ts);

CREATE MATERIALIZED VIEW analytics.events_daily_mv
ENGINE = SummingMergeTree()
ORDER BY day
AS SELECT
    toDate(ts) AS day,
    count() AS cnt
FROM analytics.events
GROUP BY day;
"#;
    let parsed = parse_ch_sql(sql);
    assert_eq!(parsed.tables.len(), 1);
    assert_eq!(parsed.tables[0].db, "analytics");
    assert_eq!(parsed.tables[0].name, "events");
    assert_eq!(parsed.tables[0].columns, vec!["user_id", "event", "ts"]);
    assert_eq!(parsed.views.len(), 1);
    assert_eq!(parsed.views[0].name, "events_daily_mv");
    assert!(parsed.views[0]
      .sources
      .iter()
      .any(|a| a.target_id == crate::ids::table_id("analytics", "events")));
  }

  #[test]
  fn skips_postgres_create_table() {
    let parsed = parse_ch_sql("CREATE TABLE users (user_id UUID, email TEXT);");
    assert!(parsed.tables.is_empty());
    assert!(parsed.views.is_empty());
  }
}
