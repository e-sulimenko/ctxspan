pub fn topic_id(name: &str) -> String {
  format!("topic:{name}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builds_topic_id() {
    assert_eq!(topic_id("user.created"), "topic:user.created");
  }
}
