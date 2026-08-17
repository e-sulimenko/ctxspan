pub fn env_id(name: &str) -> String {
  format!("env:{name}")
}

pub fn file_id(path: &str) -> String {
  format!("file:{path}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builds_ids() {
    assert_eq!(env_id("JWT_SECRET"), "env:JWT_SECRET");
    assert_eq!(file_id(".env.example"), "file:.env.example");
  }
}
