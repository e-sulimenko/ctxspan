pub const DEFAULT_DB: &str = "default";

pub fn table_id(db: &str, table: &str) -> String {
  format!("ch_table:{db}.{table}")
}

pub fn column_id(db: &str, table: &str, column: &str) -> String {
  format!("ch_column:{db}.{table}.{column}")
}

pub fn mv_id(db: &str, name: &str) -> String {
  format!("ch_mv:{db}.{name}")
}

pub fn parse_qualified(raw: &str) -> Option<(String, String)> {
  let raw = raw
    .trim()
    .trim_matches('`')
    .trim_matches('"')
    .trim_matches('\'');
  if raw.is_empty() {
    return None;
  }
  if let Some((db, table)) = raw.split_once('.') {
    let db = db.trim().trim_matches('`').trim_matches('"');
    let table = table.trim().trim_matches('`').trim_matches('"');
    if db.is_empty() || table.is_empty() {
      return None;
    }
    Some((db.to_owned(), table.to_owned()))
  } else {
    Some((DEFAULT_DB.to_owned(), raw.to_owned()))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn node_ids_follow_spec() {
    assert_eq!(table_id("analytics", "events"), "ch_table:analytics.events");
    assert_eq!(
      column_id("analytics", "events", "user_id"),
      "ch_column:analytics.events.user_id"
    );
    assert_eq!(
      mv_id("analytics", "events_daily_mv"),
      "ch_mv:analytics.events_daily_mv"
    );
  }

  #[test]
  fn unqualified_uses_default_db() {
    assert_eq!(
      parse_qualified("events"),
      Some(("default".into(), "events".into()))
    );
    assert_eq!(
      parse_qualified("analytics.events"),
      Some(("analytics".into(), "events".into()))
    );
  }
}
