pub fn migration_id(path: &str) -> String {
  format!("migration:{path}")
}

pub fn table_id(schema: &str, table: &str) -> String {
  format!("table:{}.{}", schema, table)
}

pub fn column_id(schema: &str, table: &str, column: &str) -> String {
  format!("column:{}.{}.{}", schema, table, column)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn node_ids_follow_node_ids_spec() {
    assert_eq!(
      migration_id("migrations/001_users.sql"),
      "migration:migrations/001_users.sql"
    );
    assert_eq!(table_id("public", "users"), "table:public.users");
    assert_eq!(
      column_id("public", "users", "user_id"),
      "column:public.users.user_id"
    );
  }
}
