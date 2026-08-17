pub fn env_id(name: &str) -> String {
  format!("env:{name}")
}

pub fn file_id(path: &str) -> String {
  format!("file:{path}")
}

/// Module id: repo-relative path without extension (`mod:src/config/auth`).
pub fn mod_id_from_file_path(file_path: &str) -> String {
  let without_ext = strip_ts_extension(file_path);
  format!("mod:{without_ext}")
}

fn strip_ts_extension(path: &str) -> String {
  for ext in [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"] {
    if let Some(stripped) = path.strip_suffix(ext) {
      return stripped.to_owned();
    }
  }
  path.to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builds_ids() {
    assert_eq!(env_id("JWT_SECRET"), "env:JWT_SECRET");
    assert_eq!(file_id(".env.example"), "file:.env.example");
    assert_eq!(mod_id_from_file_path("src/logger.ts"), "mod:src/logger");
  }
}
