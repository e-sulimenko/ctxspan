//! Fingerprint of every crate that can change what the extractors put into the
//! graph. It is stored in `graph.db` by the indexer, so an upgraded binary
//! rebuilds the graph instead of silently reusing stale nodes for unchanged
//! files (P-37 follow-up: a new extractor plus an incremental index kept 140
//! old `gql` ids).
//!
//! FNV-1a over sorted `(relative path, bytes)` — deterministic, no deps, and a
//! stable value for the same checkout.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn main() {
  let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
  let crates = manifest.parent().expect("crates/ directory").to_path_buf();

  let mut roots = Vec::new();
  if let Ok(entries) = fs::read_dir(&crates) {
    for entry in entries.flatten() {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      if !name.starts_with("ctxspan") {
        continue;
      }
      let src = entry.path().join("src");
      if src.is_dir() {
        roots.push(src);
      }
    }
  }
  roots.sort();

  let mut files = Vec::new();
  for root in &roots {
    println!("cargo:rerun-if-changed={}", root.display());
    collect(root, &crates, &mut files);
  }
  files.sort_by(|a, b| a.0.cmp(&b.0));

  let mut hash = FNV_OFFSET;
  for (relative, path) in &files {
    println!("cargo:rerun-if-changed={}", path.display());
    hash = fnv(hash, relative.as_bytes());
    hash = fnv(hash, &[0]);
    match fs::read(path) {
      Ok(bytes) => hash = fnv(hash, &bytes),
      Err(_) => hash = fnv(hash, b"<unreadable>"),
    }
    hash = fnv(hash, &[0]);
  }
  println!("cargo:rustc-env=CTXSPAN_EXTRACTOR_FP={hash:016x}");
}

fn collect(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
  let Ok(entries) = fs::read_dir(dir) else {
    return;
  };
  let mut entries: Vec<_> = entries.flatten().collect();
  entries.sort_by_key(|entry| entry.file_name());
  for entry in entries {
    let path = entry.path();
    if path.is_dir() {
      collect(&path, base, out);
    } else if path.extension().is_some_and(|ext| ext == "rs") {
      let relative = path
        .strip_prefix(base)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/");
      out.push((relative, path));
    }
  }
}

fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
  for byte in bytes {
    hash ^= u64::from(*byte);
    hash = hash.wrapping_mul(FNV_PRIME);
  }
  hash
}
