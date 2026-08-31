use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use assert_cmd::cargo::cargo_bin_cmd;

/// Workspace root (`graph-ai/`).
pub fn repo_root() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    .join("../..")
    .canonicalize()
    .expect("resolve repo root")
}

/// Empty directory with its own `.ctxspan/` — graph.db never touches the workspace.
pub fn isolated_work_dir(prefix: &str) -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-{prefix}-{}-{}",
    std::process::id(),
    std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap()
      .as_nanos()
  ));
  let _ = fs::remove_dir_all(&path);
  fs::create_dir_all(&path).unwrap();
  path
}

/// `ctxspan` CLI with `CTXSPAN_HOME` under `work` so tests never write `~/.ctxspan`.
pub fn ctxspan_cmd(work: &Path) -> assert_cmd::Command {
  let home = work.join("_ctxspan_home");
  fs::create_dir_all(&home).unwrap();
  let mut cmd = cargo_bin_cmd!("ctxspan");
  cmd.current_dir(work).env("CTXSPAN_HOME", &home);
  cmd
}

/// `ctxspan` CLI with explicit `CTXSPAN_HOME` (shared home across repos).
pub fn ctxspan_cmd_home(work: &Path, home: &Path) -> assert_cmd::Command {
  fs::create_dir_all(home).unwrap();
  let mut cmd = cargo_bin_cmd!("ctxspan");
  cmd.current_dir(work).env("CTXSPAN_HOME", home);
  cmd
}
pub fn ctxspan_home(work: &Path) -> PathBuf {
  let home = work.join("_ctxspan_home");
  fs::create_dir_all(&home).unwrap();
  home
}

pub fn spawn_ctxspan(work: &Path) -> Command {
  spawn_ctxspan_home(work, &ctxspan_home(work))
}

pub fn spawn_ctxspan_home(work: &Path, home: &Path) -> Command {
  fs::create_dir_all(home).unwrap();
  let mut cmd = Command::new(assert_cmd::cargo::cargo_bin("ctxspan"));
  cmd.current_dir(work).env("CTXSPAN_HOME", home);
  cmd
}

pub fn cleanup_work_dir(path: &Path) {
  let _ = fs::remove_dir_all(path);
}
