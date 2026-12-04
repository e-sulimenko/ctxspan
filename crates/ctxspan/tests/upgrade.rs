#[path = "common/mod.rs"]
mod common;

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use assert_cmd::cargo::cargo_bin;
use predicates::str::contains;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir};

#[test]
fn upgrade_help_points_at_the_github_release() {
  let work = isolated_work_dir("upgrade-help");
  ctxspan_cmd(&work)
    .args(["upgrade", "--help"])
    .assert()
    .success()
    .stdout(contains("GitHub"));
  cleanup_work_dir(&work);
}

#[test]
fn upgrade_replaces_the_running_binary() {
  let work = isolated_work_dir("upgrade-replace");
  let name = if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  };
  let bin = work.join(name);
  fs::copy(cargo_bin("ctxspan"), &bin).unwrap();
  #[cfg(unix)]
  {
    let mut perms = fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(perms.mode() | 0o755);
    fs::set_permissions(&bin, perms).unwrap();
  }
  let next = work.join("next-ctxspan");
  fs::write(&next, b"replacement-bytes").unwrap();

  let mut cmd = assert_cmd::Command::new(&bin);
  cmd
    .current_dir(&work)
    .env("CTXSPAN_UPGRADE_FILE", &next)
    .args(["upgrade"])
    .assert()
    .success()
    .stdout(contains(bin.display().to_string()));

  assert_eq!(fs::read(&bin).unwrap(), b"replacement-bytes");
  cleanup_work_dir(&work);
}
