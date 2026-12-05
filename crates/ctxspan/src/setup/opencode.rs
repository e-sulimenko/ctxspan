//! OpenCode is the only host that also gets a plugin.
//!
//! `PLUGIN_TEMPLATE` and `BIN_MARKER` are part of the contract with
//! `plugins/opencode/ctxspan.test.ts`; do not change them.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::SetupCtx;

const PLUGIN_TEMPLATE: &str = include_str!("../../../../.opencode/plugins/ctxspan.ts");
const BIN_MARKER: &str = "const DEFAULT_BIN = \"ctxspan\"";

pub fn dir(ctx: &SetupCtx) -> PathBuf {
  if let Some(dir) = &ctx.opencode_dir {
    return dir.clone();
  }
  if let Some(xdg) = &ctx.xdg_config_home {
    return xdg.join("opencode");
  }
  ctx.home.join(".config").join("opencode")
}

/// `opencode.jsonc` wins when it already exists: OpenCode applies it after
/// `opencode.json`, so a server only in the json file would be hidden.
pub fn config_path(ctx: &SetupCtx) -> PathBuf {
  let dir = dir(ctx);
  let jsonc = dir.join("opencode.jsonc");
  if jsonc.exists() {
    jsonc
  } else {
    dir.join("opencode.json")
  }
}

pub fn plugin_path(ctx: &SetupCtx) -> PathBuf {
  dir(ctx).join("plugins").join("ctxspan.ts")
}

pub fn plugin_source(bin: &Path) -> Result<String> {
  if !PLUGIN_TEMPLATE.contains(BIN_MARKER) {
    anyhow::bail!("plugin template is missing {BIN_MARKER}");
  }
  let literal = serde_json::to_string(&bin.to_string_lossy().to_string())?;
  Ok(PLUGIN_TEMPLATE.replace(BIN_MARKER, &format!("const DEFAULT_BIN = {literal}")))
}

pub fn write_plugin(ctx: &SetupCtx) -> Result<PathBuf> {
  let path = plugin_path(ctx);
  let parent = path.parent().context("plugin directory")?;
  fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
  fs::write(&path, plugin_source(&ctx.bin)?)
    .with_context(|| format!("write {}", path.display()))?;
  Ok(path)
}
