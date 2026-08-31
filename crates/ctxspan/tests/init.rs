#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use common::ctxspan_cmd;

fn temp_repo(prefix: &str) -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-{prefix}-{}-{}",
    std::process::id(),
    SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos()
  ));
  fs::create_dir_all(&path).expect("create temp repo");
  path
}

#[test]
fn init_creates_gitignore_with_ctxspan() {
  let repo = temp_repo("cli-init-gitignore");

  ctxspan_cmd(&repo)
    .arg("init")
    .assert()
    .success();

  let gitignore = fs::read_to_string(repo.join(".gitignore")).unwrap();
  assert_eq!(gitignore, ".ctxspan/\n");
  assert!(repo.join(".ctxspan").is_dir());
  assert!(!repo.join(".ctxspan").join("ctxspan.yaml").exists());

  let _ = fs::remove_dir_all(repo);
}

#[test]
fn init_appends_ctxspan_without_wiping_gitignore() {
  let repo = temp_repo("cli-init-gitignore-append");
  fs::write(repo.join(".gitignore"), "target/\n").unwrap();

  ctxspan_cmd(&repo)
    .arg("init")
    .assert()
    .success();

  let gitignore = fs::read_to_string(repo.join(".gitignore")).unwrap();
  assert_eq!(gitignore, "target/\n.ctxspan/\n");

  let _ = fs::remove_dir_all(repo);
}
