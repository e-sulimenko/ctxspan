use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

/// BLAKE3 hex digest of file bytes.
pub fn content_hash(bytes: &[u8]) -> String {
  blake3::hash(bytes).to_hex().to_string()
}

/// Read a file and return its content hash.
pub fn hash_file(path: &Path) -> Result<String> {
  let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
  Ok(content_hash(&bytes))
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::Write;

  #[test]
  fn content_hash_is_deterministic() {
    let h1 = content_hash(b"hello");
    let h2 = content_hash(b"hello");
    assert_eq!(h1, h2);
    assert_ne!(h1, content_hash(b"world"));
  }

  #[test]
  fn hash_file_roundtrip() {
    let path = std::env::temp_dir().join(format!(
      "ctxspan-hash-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"test content").unwrap();
    let hash = hash_file(&path).unwrap();
    assert_eq!(hash, content_hash(b"test content"));
    let _ = std::fs::remove_file(&path);
  }
}
