//! Host-independent install plumbing: home, binary directory, PATH, rc files.
//!
//! This is the most environment-sensitive code in `setup`; keep edits here small.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(windows, target_os = "macos"))]
use std::process::Command;

use anyhow::{Context, Result};

pub fn user_home() -> Result<PathBuf> {
  let home = env::var("HOME")
    .or_else(|_| env::var("USERPROFILE"))
    .context("HOME or USERPROFILE is required")?;
  if home.is_empty() {
    anyhow::bail!("HOME or USERPROFILE is required");
  }
  Ok(PathBuf::from(home))
}

pub fn non_empty_env(key: &str) -> Option<String> {
  env::var(key).ok().filter(|value| !value.is_empty())
}

pub fn bin_dir(home: &Path) -> Result<PathBuf> {
  if let Some(dir) = non_empty_env("CTXSPAN_SETUP_BIN_DIR") {
    return Ok(PathBuf::from(dir));
  }
  if cfg!(windows) {
    Ok(home.join("bin"))
  } else {
    Ok(home.join(".local").join("bin"))
  }
}

pub fn bin_name() -> &'static str {
  if cfg!(windows) {
    "ctxspan.exe"
  } else {
    "ctxspan"
  }
}

pub fn place_binary(dest: &Path) -> Result<()> {
  if let Some(parent) = dest.parent() {
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
  }
  let current = env::current_exe().context("locate the running ctxspan binary")?;
  if !same_file(&current, dest) {
    fs::copy(&current, dest)
      .with_context(|| format!("copy {} to {}", current.display(), dest.display()))?;
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      let mut perms = fs::metadata(dest)?.permissions();
      perms.set_mode(perms.mode() | 0o755);
      fs::set_permissions(dest, perms)?;
    }
  }
  clear_quarantine(dest);
  Ok(())
}

pub fn same_file(a: &Path, b: &Path) -> bool {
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

pub enum PathNote {
  AlreadyOnPath,
  AlreadyInRc(PathBuf),
  Appended(PathBuf),
  Skipped,
  Failed(String),
}

pub fn ensure_on_path(home: &Path, dir: &Path) -> PathNote {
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

pub fn path_contains(dir: &Path) -> bool {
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
}
