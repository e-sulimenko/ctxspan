pub fn table_id(literal: &str) -> String {
  if literal.contains('.') {
    format!("table:{literal}")
  } else {
    format!("table:public.{literal}")
  }
}

pub fn table_name(literal: &str) -> String {
  literal
    .rsplit_once('.')
    .map(|(_, name)| name.to_owned())
    .unwrap_or_else(|| literal.to_owned())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn default_schema_public() {
    assert_eq!(table_id("users"), "table:public.users");
    assert_eq!(table_name("users"), "users");
  }

  #[test]
  fn dotted_literal_keeps_schema() {
    assert_eq!(table_id("analytics.events"), "table:analytics.events");
    assert_eq!(table_name("analytics.events"), "events");
  }
}
