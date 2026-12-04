#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use std::fs;

use serde_json::Value;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir};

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
