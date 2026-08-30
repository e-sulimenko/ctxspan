pub fn table_id(schema: &str, table: &str) -> String {
  format!("table:{schema}.{table}")
}

pub fn column_id(schema: &str, table: &str, column: &str) -> String {
  format!("column:{schema}.{table}.{column}")
}

pub fn client_delegate(model: &str) -> String {
  let mut chars = model.chars();
  match chars.next() {
    Some(first) => format!("{}{}", first.to_ascii_lowercase(), chars.as_str()),
    None => String::new(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ids_and_delegate() {
    assert_eq!(table_id("public", "users"), "table:public.users");
    assert_eq!(
      column_id("public", "users", "email"),
      "column:public.users.email"
    );
    assert_eq!(client_delegate("User"), "user");
    assert_eq!(client_delegate("UserProfile"), "userProfile");
  }
}
