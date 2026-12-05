#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use std::fs;

use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, ctxspan_cmd_setup, isolated_work_dir};

fn setup_env(work: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
  let opencode = work.join("opencode");
  let bin_dir = work.join("bin");
  (opencode, bin_dir)
}

#[test]
fn setup_installs_plugin_and_mcp() {
  let work = isolated_work_dir("setup");
  let (opencode, bin_dir) = setup_env(&work);
  let bin_name = if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  };

  ctxspan_cmd(&work)
    .env("CTXSPAN_OPENCODE_DIR", &opencode)
    .env("CTXSPAN_SETUP_BIN_DIR", &bin_dir)
    .env("CTXSPAN_SETUP_SKIP_PATH", "1")
    .args(["setup"])
    .assert()
    .success();

  let bin = bin_dir.join(bin_name);
  assert!(bin.is_file(), "binary was not copied to {}", bin.display());
  let plugin = fs::read_to_string(opencode.join("plugins/ctxspan.ts")).unwrap();
  assert!(
    plugin.contains("span"),
    "installed plugin does not call span"
  );
  let literal = serde_json::to_string(&bin.display().to_string()).unwrap();
  assert!(
    plugin.contains(&format!("const DEFAULT_BIN = {literal}")),
    "plugin DEFAULT_BIN is not the copied binary"
  );
  assert!(!plugin.contains("const DEFAULT_BIN = \"ctxspan\""));

  let cfg: Value =
    serde_json::from_str(&fs::read_to_string(opencode.join("opencode.json")).unwrap()).unwrap();
  let server = &cfg["mcp"]["servers"]["ctxspan"];
  assert_eq!(server["type"], "local");
  assert_eq!(server["command"][0], bin.display().to_string());
  assert_eq!(server["command"][1], "serve");
  assert_eq!(server["protocol"], "legacy");
  assert_eq!(server["codemode"], false);

  let mut edited = cfg.clone();
  edited["mcp"]["servers"]["other"] = serde_json::json!({
    "type": "local",
    "command": ["other", "serve"]
  });
  fs::write(
    opencode.join("opencode.json"),
    format!("{}\n", serde_json::to_string_pretty(&edited).unwrap()),
  )
  .unwrap();

  ctxspan_cmd(&work)
    .env("CTXSPAN_OPENCODE_DIR", &opencode)
    .env("CTXSPAN_SETUP_BIN_DIR", &bin_dir)
    .env("CTXSPAN_SETUP_SKIP_PATH", "1")
    .args(["setup"])
    .assert()
    .success();

  let again: Value =
    serde_json::from_str(&fs::read_to_string(opencode.join("opencode.json")).unwrap()).unwrap();
  assert_eq!(again["mcp"]["servers"]["other"]["command"][0], "other");
  assert_eq!(again["mcp"]["servers"]["ctxspan"]["command"][1], "serve");

  cleanup_work_dir(&work);
}

#[test]
fn setup_writes_the_server_into_jsonc() {
  let work = isolated_work_dir("setup-jsonc");
  let (opencode, bin_dir) = setup_env(&work);
  let bin_name = if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  };
  fs::create_dir_all(&opencode).unwrap();
  fs::write(
    opencode.join("opencode.jsonc"),
    "{\n  // note\n  \"mcp\": { \"servers\": { \"other\": { \"type\": \"local\", \"command\": [\"other\"] } } }\n}\n",
  )
  .unwrap();
  fs::write(opencode.join("opencode.json"), "{\"untouched\":true}\n").unwrap();

  ctxspan_cmd(&work)
    .env("CTXSPAN_OPENCODE_DIR", &opencode)
    .env("CTXSPAN_SETUP_BIN_DIR", &bin_dir)
    .env("CTXSPAN_SETUP_SKIP_PATH", "1")
    .args(["setup"])
    .assert()
    .success()
    .stdout(predicates::str::contains("opencode.jsonc"));

  let jsonc = fs::read_to_string(opencode.join("opencode.jsonc")).unwrap();
  assert!(jsonc.contains("// note"), "comment was dropped: {jsonc}");
  assert!(
    jsonc.contains("\"other\""),
    "other server was dropped: {jsonc}"
  );
  assert!(
    jsonc.contains(&bin_dir.join(bin_name).display().to_string()),
    "ctxspan command was not written: {jsonc}"
  );
  assert_eq!(
    fs::read_to_string(opencode.join("opencode.json")).unwrap(),
    "{\"untouched\":true}\n"
  );
  assert!(opencode.join("plugins/ctxspan.ts").is_file());

  cleanup_work_dir(&work);
}

#[test]
fn setup_uses_xdg_config_home() {
  let work = isolated_work_dir("setup-xdg");
  let bin_dir = work.join("bin");
  let xdg = work.join("xdg");

  ctxspan_cmd(&work)
    .env_remove("CTXSPAN_OPENCODE_DIR")
    .env("XDG_CONFIG_HOME", &xdg)
    .env("CTXSPAN_SETUP_BIN_DIR", &bin_dir)
    .env("CTXSPAN_SETUP_SKIP_PATH", "1")
    .args(["setup"])
    .assert()
    .success();

  let cfg: Value =
    serde_json::from_str(&fs::read_to_string(xdg.join("opencode/opencode.json")).unwrap()).unwrap();
  assert_eq!(cfg["mcp"]["servers"]["ctxspan"]["command"][1], "serve");
  assert!(!work.join(".config/opencode/opencode.json").exists());

  cleanup_work_dir(&work);
}

#[test]
fn index_creates_ctxspan_when_missing() {
  let work = isolated_work_dir("index-init");
  fs::write(work.join("app.ts"), "export function ping() { return 1 }\n").unwrap();

  ctxspan_cmd(&work).args(["index"]).assert().success();

  assert!(work.join(".ctxspan").is_dir());
  assert!(work.join(".ctxspan/graph.db").is_file());

  cleanup_work_dir(&work);
}

fn home(work: &std::path::Path) -> std::path::PathBuf {
  work.join("home")
}

fn bin_path(work: &std::path::Path) -> std::path::PathBuf {
  work.join("bin").join(if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  })
}

#[test]
fn setup_cursor_is_idempotent_and_uses_the_copied_binary() {
  let work = isolated_work_dir("setup-cursor");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .success();

  let path = home(&work).join(".cursor/mcp.json");
  let first = fs::read_to_string(&path).unwrap();
  let cfg: Value = serde_json::from_str(&first).unwrap();
  assert_eq!(
    cfg["mcpServers"]["ctxspan"]["command"],
    bin_path(&work).display().to_string()
  );
  assert_eq!(cfg["mcpServers"]["ctxspan"]["args"][0], "serve");
  assert!(cfg["mcpServers"]["ctxspan"].get("type").is_none());

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .success()
    .stdout(predicates::str::contains("unchanged"));
  assert_eq!(fs::read_to_string(&path).unwrap(), first);

  cleanup_work_dir(&work);
}

#[test]
fn setup_cursor_project_writes_only_the_repo_file() {
  let work = isolated_work_dir("setup-cursor-project");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor", "--project"])
    .assert()
    .success();

  let path = work.join(".cursor/mcp.json");
  let cfg: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
  assert_eq!(
    cfg["mcpServers"]["ctxspan"]["command"],
    bin_path(&work).display().to_string()
  );
  assert!(!home(&work).join(".cursor/mcp.json").exists());

  cleanup_work_dir(&work);
}

#[test]
fn setup_claude_project_writes_stdio_mcp_json() {
  let work = isolated_work_dir("setup-claude-project");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "claude", "--project"])
    .assert()
    .success();

  let cfg: Value =
    serde_json::from_str(&fs::read_to_string(work.join(".mcp.json")).unwrap()).unwrap();
  assert_eq!(cfg["mcpServers"]["ctxspan"]["type"], "stdio");
  assert_eq!(
    cfg["mcpServers"]["ctxspan"]["command"],
    bin_path(&work).display().to_string()
  );
  assert!(!home(&work).join(".claude.json").exists());

  cleanup_work_dir(&work);
}

#[test]
fn setup_vscode_project_keeps_inputs_and_uses_servers_key() {
  let work = isolated_work_dir("setup-vscode-project");
  fs::create_dir_all(work.join(".vscode")).unwrap();
  fs::write(
    work.join(".vscode/mcp.json"),
    "{\n  \"inputs\": [{\"id\": \"token\", \"type\": \"promptString\"}],\n  \"servers\": {}\n}\n",
  )
  .unwrap();

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "vscode", "--project"])
    .assert()
    .success();

  let text = fs::read_to_string(work.join(".vscode/mcp.json")).unwrap();
  assert!(text.contains("\"inputs\""), "{text}");
  let cfg: Value = serde_json::from_str(&text).unwrap();
  assert_eq!(cfg["servers"]["ctxspan"]["type"], "stdio");
  assert_eq!(cfg["servers"]["ctxspan"]["args"][0], "serve");

  cleanup_work_dir(&work);
}

#[test]
fn setup_windsurf_project_is_manual() {
  let work = isolated_work_dir("setup-windsurf-project");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "windsurf", "--project"])
    .assert()
    .success()
    .stdout(predicates::str::contains("manual"));
  assert!(!work.join(".codeium").exists());
  assert!(!home(&work).join(".codeium").exists());

  cleanup_work_dir(&work);
}

#[test]
fn setup_all_dry_run_writes_nothing_and_lists_hosts() {
  let work = isolated_work_dir("setup-dry-run");
  let out = ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "all", "--dry-run"])
    .assert()
    .success();
  let stdout = String::from_utf8_lossy(&out.get_output().stdout).to_string();
  for host in [
    "opencode", "cursor", "claude", "vscode", "copilot", "windsurf", "devin",
  ] {
    assert!(stdout.contains(host), "missing {host} in:\n{stdout}");
  }
  assert!(!work.join("bin").exists());
  assert!(!work.join(".cursor").exists());
  assert!(!work.join(".vscode").exists());
  assert!(!work.join(".devin").exists());
  assert!(!home(&work).join(".cursor").exists());
  assert!(!home(&work).join(".config").exists());
  assert!(!home(&work).join(".codeium").exists());

  cleanup_work_dir(&work);
}

#[test]
fn setup_conflict_requires_force() {
  let work = isolated_work_dir("setup-conflict");
  let path = home(&work).join(".cursor/mcp.json");
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  let original =
    "{\"mcpServers\":{\"ctxspan\":{\"command\":\"/other/bin\",\"args\":[\"serve\"]}}}\n";
  fs::write(&path, original).unwrap();

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .failure()
    .stdout(predicates::str::contains("conflict"));
  assert_eq!(fs::read_to_string(&path).unwrap(), original);

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor", "--force"])
    .assert()
    .success();
  let cfg: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
  assert_eq!(
    cfg["mcpServers"]["ctxspan"]["command"],
    bin_path(&work).display().to_string()
  );

  cleanup_work_dir(&work);
}

#[test]
fn setup_broken_json_prints_a_snippet_hint() {
  let work = isolated_work_dir("setup-broken");
  let path = home(&work).join(".cursor/mcp.json");
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(&path, "{\"mcpServers\": ").unwrap();

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .failure()
    .stdout(predicates::str::contains("--print"));
  assert_eq!(fs::read_to_string(&path).unwrap(), "{\"mcpServers\": ");

  cleanup_work_dir(&work);
}

#[test]
fn setup_all_print_shows_every_host_and_writes_nothing() {
  let work = isolated_work_dir("setup-print");
  let out = ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "all", "--print"])
    .assert()
    .success();
  let stdout = String::from_utf8_lossy(&out.get_output().stdout).to_string();
  for host in [
    "opencode", "cursor", "claude", "vscode", "copilot", "windsurf", "devin",
  ] {
    assert!(stdout.contains(host), "missing {host} in:\n{stdout}");
  }
  assert!(stdout.contains(&bin_path(&work).display().to_string()));
  assert!(stdout.contains("claude mcp add --scope user"));
  assert!(!work.join("bin").exists());
  assert!(!home(&work).join(".cursor").exists());

  cleanup_work_dir(&work);
}

#[test]
fn setup_unknown_host_lists_valid_ids() {
  let work = isolated_work_dir("setup-unknown");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "nope"])
    .assert()
    .failure()
    .stderr(predicates::str::contains("cursor"));
  cleanup_work_dir(&work);
}

#[test]
fn setup_all_skips_global_hosts_that_are_not_installed() {
  let work = isolated_work_dir("setup-all-detect");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "all"])
    .assert()
    .success()
    .stdout(predicates::str::contains("not detected"))
    .stdout(predicates::str::contains("add --project"));
  assert!(!home(&work).join(".cursor/mcp.json").exists());
  assert!(!home(&work).join(".config/devin/mcp_config.json").exists());
  assert!(!work.join(".vscode/mcp.json").exists());
  assert!(home(&work).join(".config/opencode/opencode.json").is_file());
  cleanup_work_dir(&work);
}

#[test]
fn setup_preserves_user_keys_inside_the_ctxspan_entry() {
  let work = isolated_work_dir("setup-merge-entry");
  let path = home(&work).join(".cursor/mcp.json");
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  let seeded = serde_json::json!({
    "mcpServers": {
      "ctxspan": {
        "command": bin_path(&work).display().to_string(),
        "args": ["serve", "--old"],
        "cwd": "/tmp/work",
        "env": {"CTXSPAN_HOME": "/x"},
        "timeout": 42
      }
    }
  });
  fs::write(
    &path,
    format!("{}\n", serde_json::to_string_pretty(&seeded).unwrap()),
  )
  .unwrap();

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .success();

  let cfg: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
  let entry = &cfg["mcpServers"]["ctxspan"];
  assert_eq!(entry["command"], bin_path(&work).display().to_string());
  assert_eq!(entry["args"], serde_json::json!(["serve"]));
  assert_eq!(entry["cwd"], "/tmp/work");
  assert_eq!(entry["env"]["CTXSPAN_HOME"], "/x");
  assert_eq!(entry["timeout"], 42);

  cleanup_work_dir(&work);
}

#[cfg(unix)]
#[test]
fn setup_preserves_mode_and_new_files_are_private() {
  use std::os::unix::fs::PermissionsExt;

  let work = isolated_work_dir("setup-mode-existing");
  let path = home(&work).join(".cursor/mcp.json");
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(&path, "{}\n").unwrap();
  fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

  ctxspan_cmd_setup(&work)
    .args(["setup", "--host", "cursor"])
    .assert()
    .success();
  let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
  assert_eq!(mode, 0o600, "existing mode was not preserved: {mode:o}");

  let fresh = isolated_work_dir("setup-mode-new");
  ctxspan_cmd_setup(&fresh)
    .args(["setup", "--host", "cursor"])
    .assert()
    .success();
  let fresh_path = home(&fresh).join(".cursor/mcp.json");
  let fresh_mode = fs::metadata(&fresh_path).unwrap().permissions().mode() & 0o777;
  assert_eq!(
    fresh_mode & 0o077,
    0,
    "new config is group/world readable: {fresh_mode:o}"
  );

  cleanup_work_dir(&work);
  cleanup_work_dir(&fresh);
}

#[test]
fn setup_project_without_a_project_host_errors() {
  let work = isolated_work_dir("setup-project-only");
  ctxspan_cmd_setup(&work)
    .args(["setup", "--project"])
    .assert()
    .failure()
    .stderr(predicates::str::contains("--project needs a host"));
  assert!(!work.join("bin").exists());
  cleanup_work_dir(&work);
}
