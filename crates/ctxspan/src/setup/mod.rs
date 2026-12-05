//! `ctxspan setup` — put the binary on PATH and wire MCP servers into an IDE.
//!
//! Host file formats and paths live only in the registry below; `jsonc` owns the
//! splice editor and `paths` owns the environment plumbing.

pub mod jsonc;
mod opencode;
mod paths;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

pub use jsonc::{extract, EditError};
pub(crate) use paths::{path_contains, same_file};

const SCHEMA_OPENCODE: &str = "https://opencode.ai/config.json";

#[derive(Debug, Default)]
pub struct SetupOptions {
  /// Raw `--host` values. Empty means OpenCode (today's behaviour).
  pub hosts: Vec<String>,
  pub project: bool,
  pub dry_run: bool,
  pub force: bool,
  pub print: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigFormat {
  Json,
  Jsonc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteMode {
  Edit,
  Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
  Global,
  Project,
}

impl Scope {
  pub fn as_str(self) -> &'static str {
    match self {
      Scope::Global => "global",
      Scope::Project => "project",
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
  Exact,
  PathOnly,
  Unverified,
}

impl Level {
  pub fn as_str(self) -> &'static str {
    match self {
      Level::Exact => "exact",
      Level::PathOnly => "path-only",
      Level::Unverified => "unverified",
    }
  }
}

pub struct Verification {
  pub level: Level,
  pub source: &'static str,
  pub date: &'static str,
  pub url: &'static str,
}

pub struct HostConfig {
  pub id: &'static str,
  pub label: &'static str,
  pub global: Option<fn(&SetupCtx) -> PathBuf>,
  pub project: Option<fn(&SetupCtx) -> PathBuf>,
  pub format: ConfigFormat,
  pub key_path: &'static [&'static str],
  pub write: WriteMode,
  pub windows: WriteMode,
  pub restart: &'static str,
  pub verification: Verification,
}

/// Everything environment-dependent, resolved once. Tests inject a temp home.
pub struct SetupCtx {
  pub home: PathBuf,
  pub cwd: PathBuf,
  pub bin: PathBuf,
  pub bin_dir: PathBuf,
  pub xdg_config_home: Option<PathBuf>,
  pub copilot_home: Option<PathBuf>,
  pub opencode_dir: Option<PathBuf>,
}

impl SetupCtx {
  pub fn from_env() -> Result<Self> {
    let home = paths::user_home()?;
    let bin_dir = paths::bin_dir(&home)?;
    let bin = bin_dir.join(paths::bin_name());
    Ok(Self {
      home,
      cwd: env::current_dir().context("current directory")?,
      bin,
      bin_dir,
      xdg_config_home: paths::non_empty_env("XDG_CONFIG_HOME").map(PathBuf::from),
      copilot_home: paths::non_empty_env("COPILOT_HOME").map(PathBuf::from),
      opencode_dir: paths::non_empty_env("CTXSPAN_OPENCODE_DIR").map(PathBuf::from),
    })
  }
}

fn cursor_global(ctx: &SetupCtx) -> PathBuf {
  ctx.home.join(".cursor").join("mcp.json")
}

fn cursor_project(ctx: &SetupCtx) -> PathBuf {
  ctx.cwd.join(".cursor").join("mcp.json")
}

fn claude_global(ctx: &SetupCtx) -> PathBuf {
  ctx.home.join(".claude.json")
}

fn claude_project(ctx: &SetupCtx) -> PathBuf {
  ctx.cwd.join(".mcp.json")
}

fn vscode_project(ctx: &SetupCtx) -> PathBuf {
  ctx.cwd.join(".vscode").join("mcp.json")
}

fn copilot_global(ctx: &SetupCtx) -> PathBuf {
  ctx
    .copilot_home
    .clone()
    .unwrap_or_else(|| ctx.home.join(".copilot"))
    .join("mcp-config.json")
}

fn windsurf_global(ctx: &SetupCtx) -> PathBuf {
  ctx
    .home
    .join(".codeium")
    .join("windsurf")
    .join("mcp_config.json")
}

fn devin_global(ctx: &SetupCtx) -> PathBuf {
  #[cfg(windows)]
  {
    if let Ok(appdata) = env::var("APPDATA") {
      if !appdata.is_empty() {
        return PathBuf::from(appdata).join("devin").join("mcp_config.json");
      }
    }
  }
  ctx
    .home
    .join(".config")
    .join("devin")
    .join("mcp_config.json")
}

fn devin_project(ctx: &SetupCtx) -> PathBuf {
  ctx.cwd.join(".devin").join("mcp_config.json")
}

fn opencode_global(ctx: &SetupCtx) -> PathBuf {
  opencode::config_path(ctx)
}

const VERIFY_OPENCODE: Verification = Verification {
  level: Level::Exact,
  source: "OpenCode docs (mcp.servers, local, command array)",
  date: "2026-12-04",
  url: "https://opencode.ai/docs/mcp-servers/",
};
const VERIFY_CURSOR: Verification = Verification {
  level: Level::Exact,
  source: "VS Code MCP reference (path) + Anthropic Claude Code MCP (mcpServers shape)",
  date: "2026-12-04",
  url: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration",
};
const VERIFY_CLAUDE_GLOBAL: Verification = Verification {
  level: Level::Exact,
  source: "Claude Code MCP scopes (project .mcp.json; user ~/.claude.json is not rewritten)",
  date: "2026-12-04",
  url: "https://docs.claude.com/en/docs/claude-code/mcp",
};
const VERIFY_VSCODE: Verification = Verification {
  level: Level::Exact,
  source: "VS Code MCP reference (editor-managed Local harness, servers.*)",
  date: "2026-12-04",
  url: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration",
};
const VERIFY_COPILOT: Verification = Verification {
  level: Level::Exact,
  source: "VS Code MCP reference (Copilot mcp-config.json, mcpServers.*)",
  date: "2026-12-04",
  url: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration",
};
const VERIFY_WINDSURF: Verification = Verification {
  level: Level::PathOnly,
  source: "VS Code MCP reference (path); legacy shape no longer documented",
  date: "2026-12-04",
  url: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration",
};
const VERIFY_DEVIN: Verification = Verification {
  level: Level::Exact,
  source: "Devin CLI MCP configuration (mcp_config.json, command/args)",
  date: "2026-12-04",
  url: "https://docs.devin.ai/cli/extensibility/mcp/configuration.md",
};

static HOSTS: &[HostConfig] = &[
  HostConfig {
    id: "opencode",
    label: "OpenCode",
    global: Some(opencode_global),
    project: None,
    format: ConfigFormat::Jsonc,
    key_path: &["mcp", "servers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Edit,
    restart: "restart OpenCode",
    verification: VERIFY_OPENCODE,
  },
  HostConfig {
    id: "cursor",
    label: "Cursor",
    global: Some(cursor_global),
    project: Some(cursor_project),
    format: ConfigFormat::Json,
    key_path: &["mcpServers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Manual,
    restart: "restart Cursor completely (Cmd+Q)",
    verification: VERIFY_CURSOR,
  },
  HostConfig {
    id: "claude",
    label: "Claude Code",
    global: Some(claude_global),
    project: Some(claude_project),
    format: ConfigFormat::Json,
    key_path: &["mcpServers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Manual,
    restart: "project: approve .mcp.json; user scope: claude mcp add --scope user",
    verification: VERIFY_CLAUDE_GLOBAL,
  },
  HostConfig {
    id: "vscode",
    label: "VS Code",
    global: None,
    project: Some(vscode_project),
    format: ConfigFormat::Json,
    key_path: &["servers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Manual,
    restart: "restart VS Code",
    verification: VERIFY_VSCODE,
  },
  HostConfig {
    id: "copilot",
    label: "VS Code Copilot",
    global: Some(copilot_global),
    project: None,
    format: ConfigFormat::Json,
    key_path: &["mcpServers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Edit,
    restart: "restart VS Code",
    verification: VERIFY_COPILOT,
  },
  HostConfig {
    id: "windsurf",
    label: "Windsurf",
    global: Some(windsurf_global),
    project: None,
    format: ConfigFormat::Json,
    key_path: &["mcpServers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Manual,
    restart: "restart Windsurf",
    verification: VERIFY_WINDSURF,
  },
  HostConfig {
    id: "devin",
    label: "Devin",
    global: Some(devin_global),
    project: Some(devin_project),
    format: ConfigFormat::Json,
    key_path: &["mcpServers", "ctxspan"],
    write: WriteMode::Edit,
    windows: WriteMode::Edit,
    restart: "restart Devin",
    verification: VERIFY_DEVIN,
  },
];

pub fn hosts() -> &'static [HostConfig] {
  HOSTS
}

pub fn host_by_id(id: &str) -> Option<&'static HostConfig> {
  let id = match id {
    "claude-code" => "claude",
    "vs-code" => "vscode",
    other => other,
  };
  HOSTS.iter().find(|host| host.id == id)
}

pub fn host_ids() -> Vec<&'static str> {
  HOSTS.iter().map(|host| host.id).collect()
}

fn entry_for(host: &HostConfig, ctx: &SetupCtx) -> Value {
  let bin = ctx.bin.to_string_lossy().to_string();
  match host.id {
    "opencode" => json!({
      "type": "local",
      "command": [bin, "serve"],
      "protocol": "legacy",
      "codemode": false
    }),
    "vscode" | "copilot" | "claude" => {
      json!({"type": "stdio", "command": bin, "args": ["serve"]})
    }
    _ => json!({"command": bin, "args": ["serve"]}),
  }
}

fn path_for(host: &HostConfig, scope: Scope, ctx: &SetupCtx) -> Option<PathBuf> {
  match scope {
    Scope::Global => host.global.map(|f| f(ctx)),
    Scope::Project => host.project.map(|f| f(ctx)),
  }
}

pub(crate) fn host_path(host: &HostConfig, scope: Scope, ctx: &SetupCtx) -> Option<PathBuf> {
  path_for(host, scope, ctx)
}

pub(crate) fn write_mode(
  host: &HostConfig,
  scope: Scope,
  path: Option<&Path>,
  force: bool,
) -> WriteMode {
  effective_write(host, scope, path, force)
}

fn effective_write(host: &HostConfig, scope: Scope, path: Option<&Path>, force: bool) -> WriteMode {
  let mode = if cfg!(windows) {
    host.windows
  } else {
    host.write
  };
  if host.id == "claude" && scope == Scope::Global {
    return WriteMode::Manual;
  }
  if host.id == "windsurf" && scope == Scope::Global {
    let exists = path.map(|path| path.exists()).unwrap_or(false);
    if !exists && !force {
      return WriteMode::Manual;
    }
  }
  mode
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
  Created,
  Updated,
  Unchanged,
  Conflict,
  Manual,
  Invalid,
  Error,
}

impl Action {
  fn as_str(self) -> &'static str {
    match self {
      Action::Created => "created",
      Action::Updated => "updated",
      Action::Unchanged => "unchanged",
      Action::Conflict => "conflict",
      Action::Manual => "manual",
      Action::Invalid => "invalid",
      Action::Error => "error",
    }
  }

  fn is_failure(self) -> bool {
    matches!(self, Action::Conflict | Action::Invalid | Action::Error)
  }
}

struct HostOutcome {
  pub host: &'static HostConfig,
  pub scope: Scope,
  pub path: Option<PathBuf>,
  pub action: Action,
  pub note: Option<String>,
}

struct Target<'a> {
  host: &'a HostConfig,
  scope: Scope,
  path: Option<PathBuf>,
  detect: bool,
  requires_project: bool,
}

fn resolve_targets(options: &SetupOptions, ctx: &SetupCtx) -> Result<Vec<Target<'static>>> {
  let explicit = !options.hosts.is_empty();
  let all = explicit && options.hosts.iter().any(|host| host == "all");
  let requested: Vec<&'static str> = if !explicit {
    vec!["opencode"]
  } else if all {
    host_ids()
  } else {
    let mut out: Vec<&'static str> = Vec::new();
    for raw in &options.hosts {
      let host = host_by_id(raw).ok_or_else(|| {
        anyhow::anyhow!(
          "unknown host `{raw}`; valid hosts: {}",
          host_ids().join(", ")
        )
      })?;
      if !out.contains(&host.id) {
        out.push(host.id);
      }
    }
    out
  };

  let mut targets = Vec::new();
  for id in requested {
    let host = host_by_id(id).expect("requested host exists");
    if options.project {
      if host.project.is_some() {
        targets.push(Target {
          host,
          scope: Scope::Project,
          path: path_for(host, Scope::Project, ctx),
          detect: all,
          requires_project: false,
        });
      } else if explicit {
        targets.push(Target {
          host,
          scope: Scope::Project,
          path: None,
          detect: all,
          requires_project: false,
        });
      }
      continue;
    }
    if host.global.is_some() {
      targets.push(Target {
        host,
        scope: Scope::Global,
        path: path_for(host, Scope::Global, ctx),
        detect: all,
        requires_project: false,
      });
    } else if host.project.is_some() {
      targets.push(Target {
        host,
        scope: Scope::Project,
        path: path_for(host, Scope::Project, ctx),
        detect: all,
        requires_project: all,
      });
    }
  }
  if targets.is_empty() {
    bail!(
      "--project needs a host with a project config; try `ctxspan setup --host cursor --project` (cursor, claude, vscode, devin)"
    );
  }
  Ok(targets)
}

pub fn run_setup(options: SetupOptions) -> Result<()> {
  let ctx = SetupCtx::from_env()?;
  let targets = resolve_targets(&options, &ctx)?;

  if options.print {
    println!("binary: {}", ctx.bin.display());
    for target in &targets {
      print_snippet(target, &ctx);
    }
    return Ok(());
  }

  if !options.dry_run {
    paths::place_binary(&ctx.bin)?;
  }

  let path_note = if options.dry_run {
    if paths::path_contains(&ctx.bin_dir) {
      "already visible".to_string()
    } else {
      "would be added to PATH".to_string()
    }
  } else {
    match paths::ensure_on_path(&ctx.home, &ctx.bin_dir) {
      paths::PathNote::AlreadyOnPath => "already visible".to_string(),
      paths::PathNote::AlreadyInRc(rc) => {
        format!("already mentioned in {}", rc.display())
      }
      paths::PathNote::Appended(rc) => format!("added to {}", rc.display()),
      paths::PathNote::Skipped => "left unchanged".to_string(),
      paths::PathNote::Failed(err) => {
        eprintln!("warning: PATH was not updated ({err})");
        eprintln!("Add {} to PATH yourself.", ctx.bin_dir.display());
        "not updated".to_string()
      }
    }
  };

  let opencode_target = targets.iter().find(|target| target.host.id == "opencode");
  let plugin_note = if let Some(_target) = opencode_target {
    if options.dry_run {
      format!("would write {}", opencode::plugin_path(&ctx).display())
    } else {
      match opencode::write_plugin(&ctx) {
        Ok(path) => format!("written {}", path.display()),
        Err(err) => {
          eprintln!("warning: OpenCode plugin was not written ({err})");
          "not written".to_string()
        }
      }
    }
  } else {
    String::new()
  };

  println!("binary: {}", ctx.bin.display());
  println!("PATH: {} {}", ctx.bin_dir.display(), path_note);
  if opencode_target.is_some() {
    println!(
      "plugin: {} ({})",
      opencode::plugin_path(&ctx).display(),
      plugin_note
    );
  }
  let mut failure = false;
  for target in &targets {
    let outcome = apply_target(target, &ctx, &options);
    if outcome.action.is_failure() {
      failure = true;
    }
    print_outcome(&outcome);
    if let Some(note) = &outcome.note {
      println!("  {note}");
    }
  }

  println!("next: restart your IDE; in each repo: ctxspan index; then: ctxspan doctor");
  if failure {
    let _ = std::io::stdout().flush();
    std::process::exit(1);
  }
  Ok(())
}

fn apply_target(target: &Target<'static>, ctx: &SetupCtx, options: &SetupOptions) -> HostOutcome {
  let mut desired = entry_for(target.host, ctx);
  let Some(path) = target.path.clone() else {
    return HostOutcome {
      host: target.host,
      scope: target.scope,
      path: None,
      action: Action::Manual,
      note: Some(format!(
        "{} has no documented {} config file; run `ctxspan setup --host {} --print`",
        target.host.label,
        target.scope.as_str(),
        target.host.id
      )),
    };
  };
  let write = effective_write(target.host, target.scope, Some(&path), options.force);
  if target.requires_project && !options.project {
    return HostOutcome {
      host: target.host,
      scope: target.scope,
      path: Some(path.clone()),
      action: Action::Manual,
      note: Some(format!(
        "{} has only a project config; add --project to write {}",
        target.host.label,
        path.display()
      )),
    };
  }
  if target.detect
    && target.scope == Scope::Global
    && target.host.id != "opencode"
    && !options.force
    && !path.parent().map(|parent| parent.exists()).unwrap_or(false)
  {
    return HostOutcome {
      host: target.host,
      scope: target.scope,
      path: Some(path.clone()),
      action: Action::Manual,
      note: Some(format!(
        "{} not detected; use --force to write {} anyway, or --print for the snippet",
        target.host.label,
        path.display()
      )),
    };
  }
  if write == WriteMode::Manual {
    let note = manual_note(target.host, target.scope, &path, &desired, ctx);
    return HostOutcome {
      host: target.host,
      scope: target.scope,
      path: Some(path),
      action: Action::Manual,
      note: Some(note),
    };
  }

  let existed = path.is_file();
  let text = match read_text(&path) {
    Ok(text) => text,
    Err(err) => {
      return HostOutcome {
        host: target.host,
        scope: target.scope,
        path: Some(path),
        action: Action::Invalid,
        note: Some(format!(
          "{err}; run `ctxspan setup --host {} --print`",
          target.host.id
        )),
      }
    }
  };

  let mut action = if existed && !text.trim().is_empty() {
    match extract(&text, target.host.key_path) {
      Ok(Some(existing)) => {
        let same_command = command_of(&existing) == Some(ctx.bin.to_string_lossy().as_ref());
        if existing == desired {
          Action::Unchanged
        } else if same_command || options.force {
          // Keep user-added keys (cwd, env, timeout, …) and overwrite only the
          // keys that belong to ctxspan (command/args/type; opencode extras).
          desired = merge_entry(&existing, &desired);
          if desired == existing {
            Action::Unchanged
          } else {
            Action::Updated
          }
        } else {
          return HostOutcome {
            host: target.host,
            scope: target.scope,
            path: Some(path),
            action: Action::Conflict,
            note: Some(format!(
              "existing ctxspan command is {}; use --force to replace it",
              command_of(&existing).unwrap_or("<none>")
            )),
          };
        }
      }
      Ok(None) => Action::Updated,
      Err(err) => {
        return HostOutcome {
          host: target.host,
          scope: target.scope,
          path: Some(path.clone()),
          action: Action::Invalid,
          note: Some(format!(
            "{} is not valid JSON/JSONC ({err:?}); run `ctxspan setup --host {} --print`",
            path.display(),
            target.host.id
          )),
        }
      }
    }
  } else {
    Action::Created
  };

  if action != Action::Unchanged {
    let base = if text.trim().is_empty() {
      new_document_text(target.host)
    } else {
      text
    };
    match jsonc::upsert(&base, target.host.key_path, &desired) {
      Ok(mut next) => {
        if !next.ends_with('\n') {
          next.push('\n');
        }
        if next == base {
          action = Action::Unchanged;
        } else if options.dry_run {
          // nothing touches the disk
        } else if let Err(err) = write_atomic(&path, &next) {
          return HostOutcome {
            host: target.host,
            scope: target.scope,
            path: Some(path),
            action: Action::Error,
            note: Some(format!(
              "{err}; run `ctxspan setup --host {} --print`",
              target.host.id
            )),
          };
        }
      }
      Err(err) => {
        return HostOutcome {
          host: target.host,
          scope: target.scope,
          path: Some(path.clone()),
          action: Action::Invalid,
          note: Some(format!(
            "{} was not rewritten ({err:?}); run `ctxspan setup --host {} --print`",
            path.display(),
            target.host.id
          )),
        }
      }
    }
  }

  let note = options
    .dry_run
    .then(|| format!("dry run: {}", entry_note(target.host, &desired)));

  HostOutcome {
    host: target.host,
    scope: target.scope,
    path: Some(path),
    action,
    note,
  }
}

fn new_document_text(host: &HostConfig) -> String {
  if host.id == "opencode" {
    format!("{{\n  \"$schema\": \"{}\"\n}}\n", SCHEMA_OPENCODE)
  } else {
    "{}\n".to_string()
  }
}

fn read_text(path: &Path) -> Result<String> {
  if !path.exists() {
    return Ok(String::new());
  }
  fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
  let parent = path.parent().context("config file has no parent")?;
  fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
  // Keep the mode of an existing config (it may hold other servers' env
  // secrets); a new config is private by default.
  let existing = fs::metadata(path).ok().map(|meta| meta.permissions());
  let tmp = parent.join(format!(".{}.tmp-{}", paths::bin_name(), std::process::id()));
  let _ = fs::remove_file(&tmp);
  #[cfg(unix)]
  {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    {
      let mut file = options
        .open(&tmp)
        .with_context(|| format!("create {}", tmp.display()))?;
      file
        .write_all(text.as_bytes())
        .with_context(|| format!("write {}", tmp.display()))?;
      file
        .flush()
        .with_context(|| format!("flush {}", tmp.display()))?;
    }
  }
  #[cfg(not(unix))]
  {
    fs::write(&tmp, text).with_context(|| format!("write {}", tmp.display()))?;
  }
  if let Some(permissions) = existing {
    fs::set_permissions(&tmp, permissions)
      .with_context(|| format!("set permissions on {}", tmp.display()))?;
  }
  if let Err(err) = fs::rename(&tmp, path) {
    let _ = fs::remove_file(&tmp);
    return Err(err).with_context(|| format!("rename {} to {}", tmp.display(), path.display()));
  }
  Ok(())
}

fn command_of(value: &Value) -> Option<&str> {
  match value.get("command") {
    Some(Value::String(command)) => Some(command),
    Some(Value::Array(items)) => items.first().and_then(Value::as_str),
    _ => None,
  }
}

/// Overwrite only the keys ctxspan owns; keep user keys such as `cwd`, `env`.
fn merge_entry(existing: &Value, desired: &Value) -> Value {
  match (existing.as_object(), desired.as_object()) {
    (Some(old), Some(new)) => {
      let mut merged = old.clone();
      for (key, value) in new {
        merged.insert(key.clone(), value.clone());
      }
      Value::Object(merged)
    }
    _ => desired.clone(),
  }
}

fn entry_note(host: &HostConfig, entry: &Value) -> String {
  let key = match host.id {
    "opencode" => "mcp.servers.ctxspan (local, protocol legacy)",
    "vscode" => "servers.ctxspan",
    _ => host.key_path[0],
  };
  format!(
    "{key} = {}",
    serde_json::to_string(entry).unwrap_or_default()
  )
}

fn manual_note(
  host: &HostConfig,
  scope: Scope,
  path: &Path,
  entry: &Value,
  ctx: &SetupCtx,
) -> String {
  if host.id == "claude" && scope == Scope::Global {
    return format!(
      "user scope is {}. Do not edit it; run: claude mcp add --scope user ctxspan -- {} serve",
      path.display(),
      ctx.bin.display()
    );
  }
  let mut note = format!(
    "not written automatically; run: ctxspan setup --host {}",
    host.id
  );
  if scope == Scope::Project {
    note.push_str(" --project");
  }
  note.push_str(" --print");
  note.push_str(&format!(
    " (entry: {})",
    serde_json::to_string(entry).unwrap_or_default()
  ));
  note
}

fn print_snippet(target: &Target<'_>, ctx: &SetupCtx) {
  let Some(path) = &target.path else {
    println!(
      "# {} {}: no documented config file; no project-scope file for this host",
      target.host.id,
      target.scope.as_str()
    );
    return;
  };
  println!(
    "# {} {} {} ({})",
    target.host.id,
    target.scope.as_str(),
    path.display(),
    target.host.verification.level.as_str()
  );
  println!(
    "# verified {} {}: {} ({})",
    target.host.verification.level.as_str(),
    target.host.verification.date,
    target.host.verification.source,
    target.host.verification.url
  );
  println!(
    "# format: {}",
    match target.host.format {
      ConfigFormat::Json => "json",
      ConfigFormat::Jsonc => "jsonc",
    }
  );
  let entry = entry_for(target.host, ctx);
  if target.host.id == "claude" && target.scope == Scope::Global {
    println!(
      "# user scope is {}; do not rewrite it by hand:",
      path.display()
    );
    println!(
      "claude mcp add --scope user ctxspan -- {} serve",
      ctx.bin.display()
    );
    println!("# or add this entry under mcpServers:");
    match serde_json::to_string_pretty(&entry) {
      Ok(text) => println!("{text}"),
      Err(_) => println!("{entry}"),
    }
    println!("# then approve .mcp.json / the user entry on the first Claude Code session");
    return;
  }
  match serde_json::to_string_pretty(&entry) {
    Ok(text) => println!("{text}"),
    Err(_) => println!("{entry}"),
  }
}

fn print_outcome(outcome: &HostOutcome) {
  let path = outcome
    .path
    .as_ref()
    .map(|path| path.display().to_string())
    .unwrap_or_else(|| "-".to_string());
  println!(
    "{:<10} {:<8} {:<52} {:<10} {}",
    outcome.host.id,
    outcome.scope.as_str(),
    path,
    outcome.action.as_str(),
    outcome.host.restart
  );
}

/// Presence-only env names. Never values.
pub fn env_names() -> [&'static str; 5] {
  [
    "CTXSPAN_HOME",
    "CTXSPAN_SETUP_BIN_DIR",
    "CTXSPAN_SETUP_SKIP_PATH",
    "XDG_CONFIG_HOME",
    "COPILOT_HOME",
  ]
}

pub fn env_present_names() -> BTreeSet<&'static str> {
  env_names()
    .into_iter()
    .filter(|name| paths::non_empty_env(name).is_some())
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn ctx(home: &Path) -> SetupCtx {
    SetupCtx {
      home: home.to_path_buf(),
      cwd: home.join("repo"),
      bin: home.join(".local/bin/ctxspan"),
      bin_dir: home.join(".local/bin"),
      xdg_config_home: None,
      copilot_home: None,
      opencode_dir: None,
    }
  }

  #[test]
  fn host_aliases_and_unknown_ids() {
    assert_eq!(host_by_id("claude-code").unwrap().id, "claude");
    assert_eq!(host_by_id("vs-code").unwrap().id, "vscode");
    assert!(host_by_id("unknown").is_none());
    assert!(host_ids().contains(&"cursor"));
    assert!(host_ids().contains(&"copilot"));
  }

  #[test]
  fn entry_shapes_per_host() {
    let home = std::env::temp_dir().join("ctxspan-entry-test");
    let ctx = ctx(&home);
    let bin = ctx.bin.to_string_lossy().to_string();
    for host in hosts() {
      let entry = entry_for(host, &ctx);
      match host.id {
        "opencode" => assert_eq!(
          entry,
          json!({"type":"local","command":[bin.clone(),"serve"],"protocol":"legacy","codemode":false})
        ),
        "vscode" | "copilot" | "claude" => assert_eq!(
          entry,
          json!({"type":"stdio","command":bin.clone(),"args":["serve"]})
        ),
        _ => assert_eq!(entry, json!({"command":bin.clone(),"args":["serve"]})),
      }
    }
  }

  #[test]
  fn paths_resolve_under_the_injected_home() {
    let home = std::env::temp_dir().join("ctxspan-paths-test");
    let mut ctx = ctx(&home);
    assert_eq!(
      path_for(host_by_id("cursor").unwrap(), Scope::Global, &ctx).unwrap(),
      home.join(".cursor/mcp.json")
    );
    assert_eq!(
      path_for(host_by_id("cursor").unwrap(), Scope::Project, &ctx).unwrap(),
      home.join("repo/.cursor/mcp.json")
    );
    assert_eq!(
      path_for(host_by_id("claude").unwrap(), Scope::Project, &ctx).unwrap(),
      home.join("repo/.mcp.json")
    );
    assert_eq!(
      path_for(host_by_id("vscode").unwrap(), Scope::Project, &ctx).unwrap(),
      home.join("repo/.vscode/mcp.json")
    );
    assert_eq!(
      path_for(host_by_id("devin").unwrap(), Scope::Global, &ctx).unwrap(),
      home.join(".config/devin/mcp_config.json")
    );
    assert_eq!(
      path_for(host_by_id("windsurf").unwrap(), Scope::Global, &ctx).unwrap(),
      home.join(".codeium/windsurf/mcp_config.json")
    );
    assert_eq!(
      path_for(host_by_id("copilot").unwrap(), Scope::Global, &ctx).unwrap(),
      home.join(".copilot/mcp-config.json")
    );

    ctx.xdg_config_home = Some(home.join("xdg"));
    assert_eq!(
      path_for(host_by_id("opencode").unwrap(), Scope::Global, &ctx).unwrap(),
      home.join("xdg/opencode/opencode.json")
    );
    ctx.copilot_home = Some(home.join("copilot-home"));
    assert_eq!(
      path_for(host_by_id("copilot").unwrap(), Scope::Global, &ctx).unwrap(),
      home.join("copilot-home/mcp-config.json")
    );
  }
}
