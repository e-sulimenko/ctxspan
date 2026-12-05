//! `scripts/demo.sh` must keep working on the bundled fixtures, with and without
//! an `impact` subcommand in the binary. Unix only: the demo is bash.

#[path = "common/mod.rs"]
mod common;

#[cfg(unix)]
mod unix {
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::{Path, PathBuf};
  use std::process::{Command, Output};

  use crate::common;

  fn demo(bin: &Path, tmp: &Path, extra: &[&str]) -> Output {
    let mut cmd = Command::new("bash");
    cmd
      .arg(common::repo_root().join("scripts/demo.sh"))
      .env("CTXSPAN_BIN", bin)
      .env("TMPDIR", tmp)
      .env_remove("CTXSPAN_HOME");
    cmd.args(extra);
    cmd.output().expect("run scripts/demo.sh")
  }

  fn impact_available(bin: &Path) -> bool {
    Command::new(bin)
      .args(["impact", "--help"])
      .output()
      .map(|o| o.status.success())
      .unwrap_or(false)
  }

  /// Wrapper that reports every `impact` invocation as an unknown subcommand.
  fn without_impact(bin: &Path, dir: &Path) -> PathBuf {
    let wrapper = dir.join("ctxspan-no-impact");
    let script = format!(
      "#!/usr/bin/env bash\nif [ \"$1\" = \"impact\" ]; then exit 2; fi\nexec \"{}\" \"$@\"\n",
      bin.display()
    );
    fs::write(&wrapper, script).unwrap();
    let mut perms = fs::metadata(&wrapper).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&wrapper, perms).unwrap();
    wrapper
  }

  fn assert_no_leftovers(tmp: &Path) {
    let leftovers: Vec<_> = fs::read_dir(tmp)
      .unwrap()
      .map(|e| e.unwrap().file_name())
      .filter(|name| name.to_string_lossy().starts_with("ctxspan-demo."))
      .collect();
    assert!(
      leftovers.is_empty(),
      "demo left files in TMPDIR: {leftovers:?}"
    );
  }

  #[test]
  fn demo_runs_on_bundled_fixtures() {
    let tmp = common::isolated_work_dir("demo-tmp");
    let bin = assert_cmd::cargo::cargo_bin("ctxspan");
    let has_impact = impact_available(&bin);

    let extra: &[&str] = if has_impact { &["--strict"] } else { &[] };
    let out = demo(&bin, &tmp, extra);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
      out.status.success(),
      "demo failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    // Markers hold with and without python3 (raw JSON contains them too).
    for needle in [
      "route:POST /api/users",
      "column:public.users.user_id",
      "possibly_affected:",
      "table:public.orders",
      "demo: OK - 5 steps",
    ] {
      assert!(stdout.contains(needle), "missing {needle}\n{stdout}");
    }

    if has_impact {
      assert!(
        !stdout.contains("demo: SKIP"),
        "--strict run must not skip\n{stdout}"
      );
      assert!(
        stdout.contains("ctxspan impact"),
        "impact markdown not printed\n{stdout}"
      );
    } else {
      assert!(
        stdout.contains("demo: SKIP: this build has no 'impact' subcommand"),
        "{stdout}"
      );
    }

    assert_no_leftovers(&tmp);
    common::cleanup_work_dir(&tmp);
  }

  #[test]
  fn demo_skips_impact_gracefully() {
    let tmp = common::isolated_work_dir("demo-skip-tmp");
    let bin = assert_cmd::cargo::cargo_bin("ctxspan");
    let wrapper = without_impact(&bin, &tmp);

    let out = demo(&wrapper, &tmp, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
      out.status.success(),
      "a skipped step must not fail the demo\nstdout:\n{stdout}\nstderr:\n{}",
      String::from_utf8_lossy(&out.stderr)
    );
    assert!(
      stdout.contains("demo: SKIP: this build has no 'impact' subcommand"),
      "{stdout}"
    );
    assert!(stdout.contains("demo: OK - 5 steps, 1 skipped"), "{stdout}");

    let out = demo(&wrapper, &tmp, &["--strict"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
      !out.status.success(),
      "--strict must fail on a skipped step"
    );
    assert!(
      stderr.contains("--strict: 1 step(s) skipped"),
      "stderr:\n{stderr}"
    );

    assert_no_leftovers(&tmp);
    common::cleanup_work_dir(&tmp);
  }
}
