pub fn collection_id(name: &str) -> String {
  format!("collection:{name}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builds_collection_id() {
    assert_eq!(collection_id("users"), "collection:users");
  }
}
