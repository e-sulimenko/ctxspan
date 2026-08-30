pub fn table_id(schema: &str, table: &str) -> String {
  format!("table:{schema}.{table}")
}

pub fn column_id(schema: &str, table: &str, column: &str) -> String {
  format!("column:{schema}.{table}.{column}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ids() {
    assert_eq!(table_id("public", "users"), "table:public.users");
    assert_eq!(
      column_id("public", "users", "email"),
      "column:public.users.email"
    );
  }
}
