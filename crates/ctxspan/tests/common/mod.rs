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

/// Temp HOME + empty XDG, so host paths resolve under `work` and never under `~`.
pub fn setup_home(work: &Path) -> PathBuf {
  let home = work.join("home");
  fs::create_dir_all(&home).unwrap();
  home
}

/// `ctxspan` with an isolated HOME for `setup` / `doctor` host files.
pub fn ctxspan_cmd_setup(work: &Path) -> assert_cmd::Command {
  let home = setup_home(work);
  let mut cmd = ctxspan_cmd(work);
  cmd
    .env("HOME", &home)
    .env_remove("XDG_CONFIG_HOME")
    .env_remove("COPILOT_HOME")
    .env_remove("CTXSPAN_OPENCODE_DIR")
    .env("CTXSPAN_SETUP_BIN_DIR", work.join("bin"))
    .env("CTXSPAN_SETUP_SKIP_PATH", "1");
  cmd
}

/// The installed copy, so `doctor` sees `current_exe == installed`.
pub fn installed_ctxspan_cmd(work: &Path) -> assert_cmd::Command {
  let home = setup_home(work);
  let bin = work.join("bin").join(if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  });
  let mut cmd = assert_cmd::Command::new(bin);
  cmd
    .current_dir(work)
    .env("CTXSPAN_HOME", work.join("_ctxspan_home"))
    .env("HOME", home)
    .env_remove("XDG_CONFIG_HOME")
    .env_remove("COPILOT_HOME")
    .env_remove("CTXSPAN_OPENCODE_DIR")
    .env("CTXSPAN_SETUP_BIN_DIR", work.join("bin"))
    .env("CTXSPAN_SETUP_SKIP_PATH", "1")
    .env("PATH", setup_path(work));
  cmd
}

/// `PATH` with the setup bin dir first.
pub fn setup_path(work: &Path) -> std::ffi::OsString {
  let mut paths = vec![work.join("bin")];
  if let Some(path) = std::env::var_os("PATH") {
    paths.extend(std::env::split_paths(&path));
  }
  std::env::join_paths(paths).unwrap()
}
