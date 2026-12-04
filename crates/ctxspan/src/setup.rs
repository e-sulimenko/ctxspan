//! `ctxspan setup` — put this binary on PATH and wire OpenCode (plugin + MCP).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(windows, target_os = "macos"))]
use std::process::Command;

use anyhow::{Context, Result};
use serde_json::{json, Value};

const PLUGIN_TEMPLATE: &str = include_str!("../../../.opencode/plugins/ctxspan.ts");
const BIN_MARKER: &str = "const DEFAULT_BIN = \"ctxspan\"";

pub fn run_setup() -> Result<()> {
  let home = user_home()?;
  let bin = place_binary(&home)?;
  let bin_dir = bin.parent().context("binary directory")?.to_path_buf();
  let path_note = ensure_on_path(&home, &bin_dir);
  let opencode = opencode_dir(&home)?;
  fs::create_dir_all(opencode.join("plugins"))
    .with_context(|| format!("create {}", opencode.join("plugins").display()))?;
  let plugin_path = opencode.join("plugins").join("ctxspan.ts");
  fs::write(&plugin_path, plugin_source(&bin)?)
    .with_context(|| format!("write {}", plugin_path.display()))?;
  let mcp = install_mcp(&opencode, &bin)?;

  println!("binary: {}", bin.display());
  match path_note {
    PathNote::AlreadyOnPath => println!("PATH: {} is already visible", bin_dir.display()),
    PathNote::AlreadyInRc(rc) => {
      println!(
        "PATH: {} already mentions the binary directory",
        rc.display()
      );
      println!("Open a new terminal so `ctxspan` resolves.");
    }
    PathNote::Appended(rc) => {
      println!("PATH: added {} to {}", bin_dir.display(), rc.display());
      println!("Open a new terminal so `ctxspan` resolves.");
    }
    PathNote::Skipped => println!("PATH: left unchanged"),
    PathNote::Failed(err) => {
      eprintln!("warning: PATH was not updated ({err})");
      eprintln!("Add {} to PATH yourself.", bin_dir.display());
    }
  }
  println!("OpenCode plugin: {}", plugin_path.display());
  match mcp {
    McpInstall::Wrote(path) => {
      println!(
        "OpenCode MCP: {} (server ctxspan, local, protocol legacy)",
        path.display()
      );
    }
    McpInstall::NotJson(path) | McpInstall::NotObject(path) => {
      eprintln!(
        "warning: {} was not rewritten, so the MCP server was not added. The plugin is installed.",
        path.display()
      );
    }
  }
  println!("Restart OpenCode. In each repository: ctxspan index");
  Ok(())
}

fn plugin_source(bin: &Path) -> Result<String> {
  if !PLUGIN_TEMPLATE.contains(BIN_MARKER) {
    anyhow::bail!("plugin template is missing {BIN_MARKER}");
  }
  let literal = serde_json::to_string(&bin.to_string_lossy().to_string())?;
  Ok(PLUGIN_TEMPLATE.replace(BIN_MARKER, &format!("const DEFAULT_BIN = {literal}")))
}

fn place_binary(home: &Path) -> Result<PathBuf> {
  let dest_dir = bin_dir(home)?;
  fs::create_dir_all(&dest_dir).with_context(|| format!("create {}", dest_dir.display()))?;
  let name = if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  };
  let dest = dest_dir.join(name);
  let current = env::current_exe().context("locate the running ctxspan binary")?;
  if !same_file(&current, &dest) {
    fs::copy(&current, &dest)
      .with_context(|| format!("copy {} to {}", current.display(), dest.display()))?;
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      let mut perms = fs::metadata(&dest)?.permissions();
      perms.set_mode(perms.mode() | 0o755);
      fs::set_permissions(&dest, perms)?;
    }
  }
  clear_quarantine(&dest);
  Ok(dest)
}

fn same_file(a: &Path, b: &Path) -> bool {
  match (a.canonicalize(), b.canonicalize()) {
    (Ok(left), Ok(right)) => left == right,
    _ => false,
  }
}

fn clear_quarantine(path: &Path) {
  #[cfg(target_os = "macos")]
  {
    let _ = Command::new("xattr")
      .args(["-d", "com.apple.quarantine"])
      .arg(path)
      .status();
  }
  #[cfg(not(target_os = "macos"))]
  {
    let _ = path;
  }
}

fn bin_dir(home: &Path) -> Result<PathBuf> {
  if let Some(dir) = non_empty_env("CTXSPAN_SETUP_BIN_DIR") {
    return Ok(PathBuf::from(dir));
  }
  if cfg!(windows) {
    Ok(home.join("bin"))
  } else {
    Ok(home.join(".local").join("bin"))
  }
}

fn opencode_dir(home: &Path) -> Result<PathBuf> {
  if let Some(dir) = non_empty_env("CTXSPAN_OPENCODE_DIR") {
    return Ok(PathBuf::from(dir));
  }
  // OpenCode reads $XDG_CONFIG_HOME/opencode when that variable is set.
  if let Some(xdg) = non_empty_env("XDG_CONFIG_HOME") {
    return Ok(PathBuf::from(xdg).join("opencode"));
  }
  Ok(home.join(".config").join("opencode"))
}

fn user_home() -> Result<PathBuf> {
  let home = env::var("HOME")
    .or_else(|_| env::var("USERPROFILE"))
    .context("HOME or USERPROFILE is required")?;
  if home.is_empty() {
    anyhow::bail!("HOME or USERPROFILE is required");
  }
  Ok(PathBuf::from(home))
}

fn non_empty_env(key: &str) -> Option<String> {
  env::var(key).ok().filter(|value| !value.is_empty())
}

enum PathNote {
  AlreadyOnPath,
  AlreadyInRc(PathBuf),
  Appended(PathBuf),
  Skipped,
  Failed(String),
}

fn ensure_on_path(home: &Path, dir: &Path) -> PathNote {
  if env::var("CTXSPAN_SETUP_SKIP_PATH").ok().as_deref() == Some("1") {
    return PathNote::Skipped;
  }
  if path_contains(dir) {
    return PathNote::AlreadyOnPath;
  }
  #[cfg(windows)]
  {
    return match set_windows_user_path(dir) {
      Ok(()) => PathNote::Appended(PathBuf::from("User PATH")),
      Err(err) => PathNote::Failed(err.to_string()),
    };
  }
  #[cfg(not(windows))]
  {
    let rc = shell_rc(home);
    let line = path_export_line(dir, home);
    match append_export(&rc, &line) {
      Ok(true) => PathNote::Appended(rc),
      Ok(false) => PathNote::AlreadyInRc(rc),
      Err(err) => PathNote::Failed(err.to_string()),
    }
  }
}

fn path_contains(dir: &Path) -> bool {
  let Ok(entries) = env::var("PATH") else {
    return false;
  };
  let target = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
  env::split_paths(&entries).any(|entry| {
    let entry = if entry.as_os_str().is_empty() {
      PathBuf::from(".")
    } else {
      entry
    };
    entry.canonicalize().unwrap_or(entry) == target
  })
}

fn shell_rc(home: &Path) -> PathBuf {
  let shell = env::var("SHELL").unwrap_or_default();
  let name = Path::new(&shell)
    .file_name()
    .and_then(|name| name.to_str())
    .unwrap_or("");
  match name {
    "zsh" => home.join(".zshrc"),
    "bash" => home.join(".bashrc"),
    _ if cfg!(target_os = "macos") => home.join(".zshrc"),
    _ => home.join(".bashrc"),
  }
}

fn path_export_line(dir: &Path, home: &Path) -> String {
  let default = home.join(".local").join("bin");
  if dir == default {
    "export PATH=\"$HOME/.local/bin:$PATH\"".to_string()
  } else {
    format!("export PATH=\"{}:$PATH\"", dir.display())
  }
}

fn append_export(rc: &Path, line: &str) -> Result<bool> {
  if let Some(parent) = rc.parent() {
    if !parent.as_os_str().is_empty() {
      fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
  }
  let existing = if rc.is_file() {
    fs::read_to_string(rc).with_context(|| format!("read {}", rc.display()))?
  } else {
    String::new()
  };
  if existing
    .lines()
    .any(|existing_line| existing_line.trim() == line)
  {
    return Ok(false);
  }
  let mut next = existing;
  if !next.is_empty() && !next.ends_with('\n') {
    next.push('\n');
  }
  next.push_str(line);
  next.push('\n');
  fs::write(rc, next).with_context(|| format!("write {}", rc.display()))?;
  Ok(true)
}

#[cfg(windows)]
fn set_windows_user_path(dir: &Path) -> Result<()> {
  let dir = dir.to_string_lossy().replace('\'', "''");
  let script = format!(
    "$dir = '{dir}'\n\
     $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')\n\
     if ($userPath -like \"*$dir*\") {{ exit 0 }}\n\
     if ([string]::IsNullOrEmpty($userPath)) {{\n\
       [Environment]::SetEnvironmentVariable('Path', $dir, 'User')\n\
     }} else {{\n\
       [Environment]::SetEnvironmentVariable('Path', \"$dir;$userPath\", 'User')\n\
     }}\n"
  );
  let status = Command::new("powershell")
    .args(["-NoProfile", "-Command", &script])
    .status()
    .context("run PowerShell to update the user PATH")?;
  if !status.success() {
    anyhow::bail!("PowerShell exited with {status}");
  }
  Ok(())
}

enum McpInstall {
  Wrote(PathBuf),
  NotJson(PathBuf),
  NotObject(PathBuf),
}

fn ctxspan_server(bin: &Path) -> Value {
  json!({
    "type": "local",
    "command": [bin.to_string_lossy(), "serve"],
    "protocol": "legacy",
    "codemode": false
  })
}

fn install_mcp(opencode: &Path, bin: &Path) -> Result<McpInstall> {
  // opencode.jsonc is applied after opencode.json, so a server only in the
  // json file is hidden when the jsonc file is the one the user edits.
  let json_path = opencode.join("opencode.json");
  let jsonc_path = opencode.join("opencode.jsonc");
  let path = if jsonc_path.exists() {
    jsonc_path
  } else {
    json_path
  };
  let server = ctxspan_server(bin);
  let text = if path.exists() {
    fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?
  } else {
    String::new()
  };
  let next = if text.trim().is_empty() {
    let mut root = json!({ "$schema": "https://opencode.ai/config.json" });
    root["mcp"]["servers"]["ctxspan"] = server;
    format!("{}\n", serde_json::to_string_pretty(&root)?)
  } else {
    match upsert_ctxspan_server(&text, &server) {
      Ok(next) => next,
      Err(UpsertError::NotJson) => return Ok(McpInstall::NotJson(path)),
      Err(UpsertError::NotObject) => return Ok(McpInstall::NotObject(path)),
    }
  };
  fs::write(&path, next).with_context(|| format!("write {}", path.display()))?;
  Ok(McpInstall::Wrote(path))
}

#[derive(Debug)]
enum UpsertError {
  NotJson,
  NotObject,
}

struct ServerSite {
  mcp_open: Option<usize>,
  mcp_close: Option<usize>,
  mcp_bad: bool,
  servers_open: Option<usize>,
  servers_close: Option<usize>,
  servers_bad: bool,
  ctxspan_start: Option<usize>,
  ctxspan_end: Option<usize>,
}

fn upsert_ctxspan_server(text: &str, server: &Value) -> Result<String, UpsertError> {
  let bytes = text.as_bytes();
  let start = skip_ignored(bytes, 0);
  if start >= bytes.len() || bytes[start] != b'{' {
    return Err(UpsertError::NotJson);
  }
  let mut site = ServerSite {
    mcp_open: None,
    mcp_close: None,
    mcp_bad: false,
    servers_open: None,
    servers_close: None,
    servers_bad: false,
    ctxspan_start: None,
    ctxspan_end: None,
  };
  let end = parse_object(bytes, start, &[], &mut site).map_err(|_| UpsertError::NotJson)?;
  let after = skip_ignored(bytes, end);
  if after != bytes.len() {
    return Err(UpsertError::NotJson);
  }
  if site.mcp_bad || site.servers_bad {
    return Err(UpsertError::NotObject);
  }
  let server_json = serde_json::to_string(server).map_err(|_| UpsertError::NotJson)?;
  if let (Some(from), Some(to)) = (site.ctxspan_start, site.ctxspan_end) {
    if bytes.get(from) != Some(&b'{') {
      return Err(UpsertError::NotObject);
    }
    return Ok(format!("{}{server_json}{}", &text[..from], &text[to..]));
  }
  if let (Some(open), Some(close)) = (site.servers_open, site.servers_close) {
    return Ok(insert_property(
      text,
      open,
      close,
      &format!("\"ctxspan\": {server_json}"),
    ));
  }
  if let (Some(open), Some(close)) = (site.mcp_open, site.mcp_close) {
    let property = format!("\"servers\": {{\"ctxspan\": {server_json}}}");
    return Ok(insert_property(text, open, close, &property));
  }
  if bytes[start] != b'{' {
    return Err(UpsertError::NotObject);
  }
  let close = end - 1;
  Ok(insert_property(
    text,
    start,
    close,
    &format!("\"mcp\": {{\"servers\": {{\"ctxspan\": {server_json}}}}}"),
  ))
}

fn insert_property(text: &str, open: usize, close: usize, property: &str) -> String {
  let indent = line_indent(text, close);
  let body = &text[open + 1..close];
  let empty = skip_ignored(body.as_bytes(), 0) == body.len();
  let insertion = if empty {
    format!("\n{indent}  {property}\n{indent}")
  } else {
    format!("\n{indent}  {property},")
  };
  format!("{}{insertion}{}", &text[..open + 1], &text[open + 1..])
}

fn line_indent(text: &str, index: usize) -> String {
  let line_start = text[..index].rfind('\n').map(|pos| pos + 1).unwrap_or(0);
  text[line_start..index]
    .chars()
    .take_while(|ch| *ch == ' ' || *ch == '\t')
    .collect()
}

fn parse_object(
  bytes: &[u8],
  open: usize,
  path: &[String],
  site: &mut ServerSite,
) -> Result<usize> {
  if path_is(path, &["mcp"]) {
    site.mcp_open = Some(open);
  }
  if path_is(path, &["mcp", "servers"]) {
    site.servers_open = Some(open);
  }
  let mut index = open + 1;
  loop {
    index = skip_ignored(bytes, index);
    if index >= bytes.len() {
      anyhow::bail!("unclosed object");
    }
    if bytes[index] == b'}' {
      if path_is(path, &["mcp"]) {
        site.mcp_close = Some(index);
      }
      if path_is(path, &["mcp", "servers"]) {
        site.servers_close = Some(index);
      }
      return Ok(index + 1);
    }
    if bytes[index] != b'"' {
      anyhow::bail!("expected key");
    }
    let (key, after_key) = parse_string(bytes, index)?;
    index = skip_ignored(bytes, after_key);
    if index >= bytes.len() || bytes[index] != b':' {
      anyhow::bail!("expected colon");
    }
    index = skip_ignored(bytes, index + 1);
    let mut child = path.to_vec();
    child.push(key);
    if path_is(&child, &["mcp"]) && bytes.get(index) != Some(&b'{') {
      site.mcp_bad = true;
    }
    if path_is(&child, &["mcp", "servers"]) && bytes.get(index) != Some(&b'{') {
      site.servers_bad = true;
    }
    if path_is(&child, &["mcp", "servers", "ctxspan"]) {
      site.ctxspan_start = Some(index);
    }
    index = parse_value(bytes, index, &child, site)?;
    if path_is(&child, &["mcp", "servers", "ctxspan"]) {
      site.ctxspan_end = Some(index);
    }
    index = skip_ignored(bytes, index);
    if index < bytes.len() && bytes[index] == b',' {
      index += 1;
    }
  }
}

fn parse_value(
  bytes: &[u8],
  index: usize,
  path: &[String],
  site: &mut ServerSite,
) -> Result<usize> {
  if index >= bytes.len() {
    anyhow::bail!("expected value");
  }
  match bytes[index] {
    b'{' => parse_object(bytes, index, path, site),
    b'[' => parse_array(bytes, index, site),
    b'"' => Ok(parse_string(bytes, index)?.1),
    _ => {
      let mut end = index;
      while end < bytes.len()
        && !matches!(
          bytes[end],
          b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t' | b'/'
        )
      {
        end += 1;
      }
      if end == index {
        anyhow::bail!("expected value");
      }
      Ok(end)
    }
  }
}

fn parse_array(bytes: &[u8], open: usize, site: &mut ServerSite) -> Result<usize> {
  let mut index = open + 1;
  loop {
    index = skip_ignored(bytes, index);
    if index >= bytes.len() {
      anyhow::bail!("unclosed array");
    }
    if bytes[index] == b']' {
      return Ok(index + 1);
    }
    index = parse_value(bytes, index, &[], site)?;
    index = skip_ignored(bytes, index);
    if index < bytes.len() && bytes[index] == b',' {
      index += 1;
    }
  }
}

fn parse_string(bytes: &[u8], start: usize) -> Result<(String, usize)> {
  let mut index = start + 1;
  let mut raw = Vec::new();
  while index < bytes.len() {
    match bytes[index] {
      b'\\' => {
        index += 1;
        if index >= bytes.len() {
          anyhow::bail!("truncated escape");
        }
        raw.push(bytes[index]);
        index += 1;
      }
      b'"' => {
        let text = String::from_utf8_lossy(&raw).into_owned();
        return Ok((text, index + 1));
      }
      byte => {
        raw.push(byte);
        index += 1;
      }
    }
  }
  anyhow::bail!("unterminated string")
}

fn path_is(path: &[String], expected: &[&str]) -> bool {
  path.len() == expected.len() && path.iter().zip(expected).all(|(got, want)| got == want)
}

fn skip_ignored(bytes: &[u8], mut index: usize) -> usize {
  loop {
    if index >= bytes.len() {
      return index;
    }
    match bytes[index] {
      b' ' | b'\t' | b'\n' | b'\r' => index += 1,
      b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'/' => {
        index += 2;
        while index < bytes.len() && bytes[index] != b'\n' {
          index += 1;
        }
      }
      b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'*' => {
        index += 2;
        while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
          index += 1;
        }
        index = (index + 2).min(bytes.len());
      }
      _ => return index,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn export_line_is_appended_once() {
    let dir = std::env::temp_dir().join(format!(
      "ctxspan-setup-rc-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let rc = dir.join(".zshrc");
    fs::write(&rc, "# existing\n").unwrap();
    let line = "export PATH=\"$HOME/.local/bin:$PATH\"";
    assert!(append_export(&rc, line).unwrap());
    assert!(!append_export(&rc, line).unwrap());
    let text = fs::read_to_string(&rc).unwrap();
    assert_eq!(text.matches(line).count(), 1);
    assert!(text.starts_with("# existing\n"));
    let _ = fs::remove_dir_all(&dir);
  }

  fn server() -> Value {
    json!({
      "type": "local",
      "command": ["/home/user/.local/bin/ctxspan", "serve"],
      "protocol": "legacy",
      "codemode": false
    })
  }

  fn ctxspan_command(text: &str) -> String {
    let bytes = text.as_bytes();
    let start = skip_ignored(bytes, 0);
    let mut site = ServerSite {
      mcp_open: None,
      mcp_close: None,
      mcp_bad: false,
      servers_open: None,
      servers_close: None,
      servers_bad: false,
      ctxspan_start: None,
      ctxspan_end: None,
    };
    let end = parse_object(bytes, start, &[], &mut site).unwrap();
    assert_eq!(skip_ignored(bytes, end), bytes.len());
    let value = &text[site.ctxspan_start.unwrap()..site.ctxspan_end.unwrap()];
    let parsed: Value = serde_json::from_str(value).unwrap();
    parsed["command"][0].as_str().unwrap().to_string()
  }

  #[test]
  fn jsonc_keeps_comments_and_gains_the_server() {
    let text = "{\n  // model\n  \"model\": \"anthropic/claude\",\n  \"mcp\": { \"servers\": { \"other\": { \"type\": \"local\" } } }\n}\n";
    let next = upsert_ctxspan_server(text, &server()).unwrap();
    assert!(next.contains("// model"));
    assert!(next.contains("\"other\""));
    assert_eq!(ctxspan_command(&next), "/home/user/.local/bin/ctxspan");
  }

  #[test]
  fn jsonc_replaces_an_existing_ctxspan_server() {
    let text = "{ \"mcp\": { \"servers\": { \"ctxspan\": { \"command\": [\"old\"] } } } }\n";
    let next = upsert_ctxspan_server(text, &server()).unwrap();
    assert_eq!(ctxspan_command(&next), "/home/user/.local/bin/ctxspan");
    assert!(!next.contains("\"old\""));
  }

  #[test]
  fn jsonc_inserts_into_an_empty_mcp_object() {
    let text = "{ /* keep */ \"mcp\": {} }\n";
    let next = upsert_ctxspan_server(text, &server()).unwrap();
    assert!(next.contains("/* keep */"));
    assert_eq!(ctxspan_command(&next), "/home/user/.local/bin/ctxspan");
  }

  #[test]
  fn a_non_object_mcp_is_left_unread() {
    let text = "{ \"mcp\": [] }\n";
    assert!(matches!(
      upsert_ctxspan_server(text, &server()),
      Err(UpsertError::NotObject)
    ));
  }
}
