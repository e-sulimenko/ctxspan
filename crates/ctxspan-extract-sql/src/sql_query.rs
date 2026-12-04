use crate::ids::{column_id, table_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryAccess {
  pub kind: &'static str,
  pub target_id: String,
}

pub const READS: &str = "READS";
pub const WRITES: &str = "WRITES";

pub fn parse_sql_query(sql: &str) -> Vec<QueryAccess> {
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
  } else if upper.starts_with("SELECT") {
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
  let Some(table_raw) = take_until_keywords(rest, &["("]) else {
    return Vec::new();
  };
  let Some((schema, table)) = parse_table_name(table_raw) else {
    return Vec::new();
  };
  let table_node = table_id(&schema, &table);

  let Some(open) = rest.find('(') else {
    return Vec::new();
  };
  let after_open = &rest[open + 1..];
  let Some(close_offset) = after_open.find(')') else {
    return Vec::new();
  };
  let close = open + 1 + close_offset;
  let columns_part = rest[open + 1..close].trim();
  let mut accesses = vec![QueryAccess {
    kind: WRITES,
    target_id: table_node,
  }];

  if columns_part == "*" || columns_part.is_empty() {
    return accesses;
  }

  for column in columns_part.split(',') {
    let column = column.trim().trim_matches('"').trim_matches('`');
    if !column.is_empty() && !column.starts_with('$') {
      accesses.push(QueryAccess {
        kind: WRITES,
        target_id: column_id(&schema, &table, column),
      });
    }
  }
  accesses
}

fn parse_update(statement: &str) -> Vec<QueryAccess> {
  let Some(idx) = ctxspan_core::find_ascii_ignore_case(statement, "UPDATE") else {
    return Vec::new();
  };
  let rest = statement[idx + "UPDATE".len()..].trim_start();
  let Some(table_part) = take_until_keywords(rest, &["SET"]) else {
    return Vec::new();
  };
  let Some((schema, table)) = parse_table_name(table_part) else {
    return Vec::new();
  };
  let table_node = table_id(&schema, &table);

  let mut accesses = vec![QueryAccess {
    kind: WRITES,
    target_id: table_node,
  }];

  let Some(set_idx) = ctxspan_core::find_ascii_ignore_case(statement, " SET ") else {
    return accesses;
  };
  let set_part = statement[set_idx + " SET ".len()..].trim();
  let Some(set_body) = take_until_keywords(set_part, &["WHERE", "RETURNING"]) else {
    return accesses;
  };
  for assignment in set_body.split(',') {
    let Some(column) = assignment.split('=').next() else {
      continue;
    };
    let column = column.trim().trim_matches('"');
    if !column.is_empty() {
      accesses.push(QueryAccess {
        kind: WRITES,
        target_id: column_id(&schema, &table, column),
      });
    }
  }
  dedupe_accesses(accesses)
}

fn parse_delete(statement: &str) -> Vec<QueryAccess> {
  let Some(idx) = ctxspan_core::find_ascii_ignore_case(statement, "DELETE FROM") else {
    return Vec::new();
  };
  let rest = statement[idx + "DELETE FROM".len()..].trim_start();
  let Some(table_part) = take_until_keywords(rest, &["WHERE", "RETURNING", "USING"]) else {
    return Vec::new();
  };
  let Some((schema, table)) = parse_table_name(table_part) else {
    return Vec::new();
  };
  vec![QueryAccess {
    kind: WRITES,
    target_id: table_id(&schema, &table),
  }]
}

fn parse_select(statement: &str) -> Vec<QueryAccess> {
  let Some(from_idx) = ctxspan_core::find_ascii_ignore_case(statement, " FROM ") else {
    return Vec::new();
  };
  let after_from = statement[from_idx + " FROM ".len()..].trim_start();
  let Some(table_part) = take_until_keywords(
    after_from,
    &[
      "WHERE", "JOIN", "GROUP", "ORDER", "LIMIT", "OFFSET", "UNION", ";",
    ],
  ) else {
    return Vec::new();
  };
  let Some(first_token) = table_part.split_whitespace().next() else {
    return Vec::new();
  };
  let Some((schema, table)) = parse_table_name(first_token) else {
    return Vec::new();
  };
  let table_node = table_id(&schema, &table);

  let select_part = statement[..from_idx].trim();
  let columns_part = select_part
    .strip_prefix("SELECT")
    .or_else(|| select_part.strip_prefix("select"))
    .unwrap_or(select_part)
    .trim();

  if columns_part == "*" {
    return vec![QueryAccess {
      kind: READS,
      target_id: table_node,
    }];
  }

  let mut accesses = Vec::new();
  for column in columns_part.split(',') {
    let column = column.trim();
    if column.is_empty() || column == "*" {
      accesses.push(QueryAccess {
        kind: READS,
        target_id: table_node.clone(),
      });
      continue;
    }
    let name = column
      .rsplit('.')
      .next()
      .unwrap_or(column)
      .split_whitespace()
      .next()
      .unwrap_or(column)
      .trim_matches('"');
    if !name.is_empty() && name != "*" {
      accesses.push(QueryAccess {
        kind: READS,
        target_id: column_id(&schema, &table, name),
      });
    }
  }

  if accesses.is_empty() {
    accesses.push(QueryAccess {
      kind: READS,
      target_id: table_node,
    });
  }
  dedupe_accesses(accesses)
}

fn parse_table_name(raw: &str) -> Option<(String, String)> {
  let raw = raw.trim().trim_matches('"');
  if raw.is_empty() {
    return None;
  }
  if let Some((schema, table)) = raw.split_once('.') {
    Some((
      schema.trim().trim_matches('"').to_owned(),
      table.trim().trim_matches('"').to_owned(),
    ))
  } else {
    Some(("public".to_owned(), raw.to_owned()))
  }
}

fn take_until_keywords<'a>(input: &'a str, keywords: &[&str]) -> Option<&'a str> {
  let mut end = input.len();
  for keyword in keywords {
    if let Some(idx) = ctxspan_core::find_ascii_ignore_case(input, &format!(" {keyword} ")) {
      end = end.min(idx);
    } else if let Some(idx) = ctxspan_core::find_ascii_ignore_case(input, &format!(" {keyword}")) {
      if idx == 0 || !input[..idx].trim().contains(' ') {
        end = end.min(idx);
      }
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
  fn parse_insert_columns() {
    let accesses = parse_sql_query("INSERT INTO users (user_id) VALUES ($1)");
    assert!(accesses
      .iter()
      .any(|a| { a.kind == WRITES && a.target_id == "column:public.users.user_id" }));
  }

  #[test]
  fn parse_select_after_hash_comment() {
    let accesses = parse_sql_query("# Журнал\nSELECT user_id FROM public.users WHERE id = $1");
    assert!(accesses
      .iter()
      .any(|a| { a.kind == READS && a.target_id == "column:public.users.user_id" }));
  }

  #[test]
  fn parse_select_column() {
    let accesses = parse_sql_query("SELECT user_id FROM public.users WHERE id = $1");
    assert!(accesses
      .iter()
      .any(|a| { a.kind == READS && a.target_id == "column:public.users.user_id" }));
  }

  #[test]
  fn parse_update_table() {
    let accesses = parse_sql_query("UPDATE users SET email = $1 WHERE user_id = $2");
    assert!(accesses
      .iter()
      .any(|a| a.kind == WRITES && a.target_id == "table:public.users"));
  }
}
