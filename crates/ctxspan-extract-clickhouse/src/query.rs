use crate::ids::{column_id, parse_qualified, table_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryAccess {
  pub kind: &'static str,
  pub target_id: String,
}

pub const READS: &str = "READS";
pub const WRITES: &str = "WRITES";

pub fn parse_ch_query(sql: &str) -> Vec<QueryAccess> {
  let normalized = strip_comments(sql);
  let statement = normalized.split(';').next().unwrap_or(&normalized).trim();
  if statement.is_empty() {
    return Vec::new();
  }

  let upper = statement.to_uppercase();
  if upper.starts_with("INSERT INTO") {
    parse_insert(statement)
  } else if upper.starts_with("UPDATE") {
    parse_update(statement)
  } else if upper.starts_with("DELETE FROM") {
    parse_delete(statement)
  } else if upper.contains("SELECT") {
    parse_select(statement)
  } else {
    Vec::new()
  }
}

fn parse_insert(statement: &str) -> Vec<QueryAccess> {
  let Some(idx) = ctxspan_core::find_ascii_ignore_case(statement, "INSERT INTO") else {
    return Vec::new();
  };
  let rest = statement[idx + "INSERT INTO".len()..].trim_start();
  let Some(table_raw) = take_until_keywords(rest, &["(", "FORMAT", "VALUES", "SELECT"]) else {
    return Vec::new();
  };
  let Some((db, table)) = parse_qualified(table_raw) else {
    return Vec::new();
  };
  vec![QueryAccess {
    kind: WRITES,
    target_id: table_id(&db, &table),
  }]
}

fn parse_update(statement: &str) -> Vec<QueryAccess> {
  let Some(idx) = ctxspan_core::find_ascii_ignore_case(statement, "UPDATE") else {
    return Vec::new();
  };
  let rest = statement[idx + "UPDATE".len()..].trim_start();
  let Some(table_part) = take_until_keywords(rest, &["SET"]) else {
    return Vec::new();
  };
  let Some((db, table)) = parse_qualified(table_part) else {
    return Vec::new();
  };
  vec![QueryAccess {
    kind: WRITES,
    target_id: table_id(&db, &table),
  }]
}

fn parse_delete(statement: &str) -> Vec<QueryAccess> {
  let Some(idx) = ctxspan_core::find_ascii_ignore_case(statement, "DELETE FROM") else {
    return Vec::new();
  };
  let rest = statement[idx + "DELETE FROM".len()..].trim_start();
  let Some(table_part) = take_until_keywords(rest, &["WHERE", "SETTINGS"]) else {
    return Vec::new();
  };
  let Some((db, table)) = parse_qualified(table_part) else {
    return Vec::new();
  };
  vec![QueryAccess {
    kind: WRITES,
    target_id: table_id(&db, &table),
  }]
}

fn parse_select(statement: &str) -> Vec<QueryAccess> {
  let Some((select_part, after_from)) = split_from(statement) else {
    return Vec::new();
  };
  let Some(table_part) = take_until_keywords(
    after_from,
    &[
      "WHERE", "JOIN", "GROUP", "ORDER", "LIMIT", "OFFSET", "UNION", "SETTINGS", "PREWHERE", ";",
    ],
  ) else {
    return Vec::new();
  };
  let Some(first_token) = table_part.split_whitespace().next() else {
    return Vec::new();
  };
  let Some((db, table)) = parse_qualified(first_token) else {
    return Vec::new();
  };
  let table_node = table_id(&db, &table);

  let columns_part = select_part
    .rsplit_once("SELECT")
    .or_else(|| select_part.rsplit_once("select"))
    .map(|(_, rest)| rest.trim())
    .unwrap_or(select_part);

  if columns_part == "*" {
    return vec![QueryAccess {
      kind: READS,
      target_id: table_node,
    }];
  }

  let mut accesses = vec![QueryAccess {
    kind: READS,
    target_id: table_node.clone(),
  }];
  for column in columns_part.split(',') {
    let column = column.trim();
    if column.is_empty() || column == "*" || column.contains('(') {
      continue;
    }
    let name = column
      .rsplit('.')
      .next()
      .unwrap_or(column)
      .split_whitespace()
      .next()
      .unwrap_or(column)
      .trim_matches('`')
      .trim_matches('"');
    if !name.is_empty() && name != "*" && is_ident(name) {
      accesses.push(QueryAccess {
        kind: READS,
        target_id: column_id(&db, &table, name),
      });
    }
  }
  dedupe_accesses(accesses)
}

fn split_from(statement: &str) -> Option<(&str, &str)> {
  for pat in [" FROM ", "\nFROM ", "\tFROM "] {
    if let Some(idx) = ctxspan_core::find_ascii_ignore_case(statement, pat) {
      return Some((
        statement[..idx].trim(),
        statement[idx + pat.len()..].trim_start(),
      ));
    }
  }
  None
}

fn is_ident(name: &str) -> bool {
  let mut chars = name.chars();
  match chars.next() {
    Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
    _ => return false,
  }
  chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn take_until_keywords<'a>(input: &'a str, keywords: &[&str]) -> Option<&'a str> {
  let mut end = input.len();
  for keyword in keywords {
    if *keyword == "(" {
      if let Some(idx) = input.find('(') {
        end = end.min(idx);
      }
      continue;
    }
    if let Some(idx) = ctxspan_core::find_ascii_ignore_case(input, &format!(" {keyword} ")) {
      end = end.min(idx);
    } else if let Some(idx) = ctxspan_core::find_ascii_ignore_case(input, &format!(" {keyword}")) {
      end = end.min(idx);
    }
  }
  let slice = input[..end].trim();
  if slice.is_empty() {
    None
  } else {
    Some(slice)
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

fn dedupe_accesses(accesses: Vec<QueryAccess>) -> Vec<QueryAccess> {
  let mut out: Vec<QueryAccess> = Vec::new();
  for access in accesses {
    if !out
      .iter()
      .any(|a| a.kind == access.kind && a.target_id == access.target_id)
    {
      out.push(access);
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn select_qualified_table_and_column() {
    let accesses = parse_ch_query("SELECT user_id FROM analytics.events");
    assert!(accesses
      .iter()
      .any(|a| a.kind == READS && a.target_id == "ch_table:analytics.events"));
    assert!(accesses
      .iter()
      .any(|a| a.kind == READS && a.target_id == "ch_column:analytics.events.user_id"));
  }

  #[test]
  fn select_skips_function_columns() {
    let accesses = parse_ch_query("SELECT count() FROM analytics.events");
    assert_eq!(accesses.len(), 1);
    assert_eq!(accesses[0].target_id, "ch_table:analytics.events");
  }

  #[test]
  fn select_newline_from() {
    let accesses = parse_ch_query("SELECT count()\nFROM analytics.events\nGROUP BY 1");
    assert!(accesses
      .iter()
      .any(|a| a.kind == READS && a.target_id == "ch_table:analytics.events"));
  }

  #[test]
  fn insert_unqualified_uses_default_db() {
    let accesses = parse_ch_query("INSERT INTO events VALUES (1)");
    assert!(accesses
      .iter()
      .any(|a| a.kind == WRITES && a.target_id == "ch_table:default.events"));
  }
}
