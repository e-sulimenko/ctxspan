/// Parse `.env.example` / dotenv lines into variable names.
pub fn parse_env_example(content: &str) -> Vec<String> {
  let mut keys = Vec::new();
  for line in content.lines() {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
      continue;
    }
    let key = line
      .split_once('=')
      .map(|(k, _)| k.trim())
      .unwrap_or(line);
    if !key.is_empty() {
      keys.push(key.to_owned());
    }
  }
  keys
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parses_key_value_and_comments() {
    let content = "# comment\nJWT_SECRET=changeme\nPORT\n\n# end\nDB_URL=postgres://x\n";
    let keys = parse_env_example(content);
    assert_eq!(
      keys,
      vec![
        "JWT_SECRET".to_owned(),
        "PORT".to_owned(),
        "DB_URL".to_owned(),
      ]
    );
  }
}
