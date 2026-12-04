//! `ctxspan upgrade` — replace this binary with the latest GitHub release for this OS.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

const REPO: &str = "e-sulimenko/ctxspan";
const LATEST: &str = "https://api.github.com/repos/e-sulimenko/ctxspan/releases/latest";
const RELEASES: &str = "https://github.com/e-sulimenko/ctxspan/releases";

#[derive(Debug, Deserialize)]
struct Release {
  tag_name: String,
  assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
  name: String,
  browser_download_url: String,
}

pub fn run_upgrade() -> Result<()> {
  let dest = env::current_exe().context("locate the running ctxspan binary")?;
  if let Some(path) = non_empty_env("CTXSPAN_UPGRADE_FILE") {
    let source = PathBuf::from(path);
    if !source.is_file() {
      bail!("upgrade file not found: {}", source.display());
    }
    replace_with(&dest, &source)?;
    println!("replaced {} from {}", dest.display(), source.display());
    return Ok(());
  }

  let names = asset_names(env::consts::OS, env::consts::ARCH)?;
  let release = fetch_latest()?;
  let asset = pick_asset(&release.assets, &names)?;
  println!("release: {}", release.tag_name);
  println!("file: {}", asset.name);
  let tmp = partial_path(&dest);
  download(&asset.browser_download_url, &tmp)?;
  if let Err(err) = swap_in(&dest, &tmp) {
    let _ = fs::remove_file(&tmp);
    return Err(err);
  }
  println!("replaced {}", dest.display());
  Ok(())
}

fn non_empty_env(key: &str) -> Option<String> {
  env::var(key).ok().filter(|value| !value.is_empty())
}

/// curl, then the same request again when a proxy answers 407.
///
/// A corporate proxy often answers 407 while the release page still opens in
/// a browser. The second try skips the proxy. In WSL a third try uses Windows
/// `curl.exe`, which can answer that proxy with the Windows login.
fn curl_run(args: &[&str]) -> Result<std::process::Output> {
  let owned: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
  let first = Command::new("curl")
    .args(&owned)
    .output()
    .context("run curl")?;
  if first.status.success() || !is_proxy_auth(&String::from_utf8_lossy(&first.stderr)) {
    return Ok(first);
  }
  let mut direct = vec!["--noproxy".to_string(), "*".to_string()];
  direct.extend(owned.iter().cloned());
  let second = Command::new("curl")
    .args(&direct)
    .output()
    .context("run curl without the proxy")?;
  if second.status.success() {
    return Ok(second);
  }
  if let Some(program) = windows_curl() {
    let mut authed = vec![
      "--proxy-anyauth".to_string(),
      "--proxy-user".to_string(),
      ":".to_string(),
    ];
    authed.extend(owned);
    if let Ok(third) = Command::new(program).args(&authed).output() {
      if third.status.success() {
        return Ok(third);
      }
    }
  }
  Ok(first)
}

fn windows_curl() -> Option<&'static str> {
  if cfg!(windows) || in_wsl() {
    Some(if cfg!(windows) { "curl" } else { "curl.exe" })
  } else {
    None
  }
}

fn in_wsl() -> bool {
  #[cfg(any(target_os = "macos", target_os = "windows"))]
  {
    false
  }
  #[cfg(not(any(target_os = "macos", target_os = "windows")))]
  {
    if env::var_os("WSL_DISTRO_NAME").is_some() || env::var_os("WSL_INTEROP").is_some() {
      return true;
    }
    fs::read_to_string("/proc/sys/kernel/osrelease")
      .map(|text| {
        let text = text.to_ascii_lowercase();
        text.contains("microsoft") || text.contains("wsl")
      })
      .unwrap_or(false)
  }
}

fn is_proxy_auth(stderr: &str) -> bool {
  stderr.contains("error: 407")
}

fn fetch_error(stderr: &str) -> String {
  if is_proxy_auth(stderr) {
    proxy_blocked("could not read the latest release")
  } else if stderr.contains("404") {
    format!("no published release at {RELEASES}")
  } else {
    format!(
      "could not read the latest release ({REPO}): {}",
      stderr.trim()
    )
  }
}

fn transfer_error(stderr: &str) -> String {
  if is_proxy_auth(stderr) {
    proxy_blocked("download failed")
  } else {
    format!("download failed: {}. See {RELEASES}", stderr.trim())
  }
}

fn proxy_blocked(what: &str) -> String {
  format!(
    "{what}: a proxy asked for authentication (HTTP 407) before GitHub answered.{hint} The release list is {RELEASES}. Run the command again with HTTPS_PROXY and HTTP_PROXY unset when GitHub is reachable directly, or download the file in a browser.",
    hint = proxy_hint()
  )
}

fn proxy_hint() -> String {
  for key in [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
  ] {
    if let Some(value) = non_empty_env(key) {
      return format!(" {key} points at {}.", proxy_host(&value));
    }
  }
  String::new()
}

fn proxy_host(url: &str) -> String {
  let rest = url.split("://").nth(1).unwrap_or(url);
  let host = rest.split('@').next_back().unwrap_or(rest);
  let host = host.split('/').next().unwrap_or(host);
  if host.is_empty() {
    "a proxy".to_string()
  } else {
    host.to_string()
  }
}

/// Release file names for this OS, first match wins.
pub(crate) fn asset_names(os: &str, arch: &str) -> Result<Vec<&'static str>> {
  let names = match (os, arch) {
    ("macos", "aarch64") => &["ctxspan-macos-aarch64"][..],
    ("macos", "x86_64") => &["ctxspan-macos-x86_64"][..],
    ("linux", "x86_64") => &["ctxspan-linux-x86_64", "ctxspan-ubuntu-x86_64"][..],
    ("linux", "aarch64") => &["ctxspan-linux-aarch64", "ctxspan-ubuntu-aarch64"][..],
    ("windows", "x86_64") => &["ctxspan-windows-x86_64.exe"][..],
    _ => bail!("no release file for {os} {arch}"),
  };
  Ok(names.to_vec())
}

fn pick_asset<'a>(assets: &'a [Asset], names: &[&str]) -> Result<&'a Asset> {
  for name in names {
    if let Some(asset) = assets.iter().find(|asset| asset.name == *name) {
      if !trusted_download_url(&asset.browser_download_url) {
        bail!("release file {name} has an unexpected download URL");
      }
      return Ok(asset);
    }
  }
  let have: Vec<&str> = assets.iter().map(|asset| asset.name.as_str()).collect();
  let listed = if have.is_empty() {
    "no files".to_string()
  } else {
    have.join(", ")
  };
  bail!(
    "latest release has no file for this system (looked for {}). The release has: {listed}. See {RELEASES}",
    names.join(", ")
  )
}

fn trusted_download_url(url: &str) -> bool {
  let Some(rest) = url.strip_prefix("https://") else {
    return false;
  };
  let host = rest.split('/').next().unwrap_or("");
  host == "github.com"
    || host == "api.github.com"
    || host == "objects.githubusercontent.com"
    || host == "release-assets.githubusercontent.com"
    || host.ends_with(".githubusercontent.com")
}

fn fetch_latest() -> Result<Release> {
  let output = curl_run(&[
    "-fsSL",
    "--connect-timeout",
    "20",
    "-A",
    "ctxspan",
    "-H",
    "Accept: application/vnd.github+json",
    LATEST,
  ])?;
  if !output.status.success() {
    bail!("{}", fetch_error(&String::from_utf8_lossy(&output.stderr)));
  }
  serde_json::from_slice(&output.stdout).context("parse the GitHub release")
}

fn download(url: &str, dest: &Path) -> Result<()> {
  if !trusted_download_url(url) {
    bail!("refusing to download {url}");
  }
  let output = curl_run(&[
    "-fsSL",
    "--retry",
    "2",
    "--connect-timeout",
    "20",
    "-A",
    "ctxspan",
    "-o",
    &dest.to_string_lossy(),
    url,
  ])?;
  if !output.status.success() {
    let _ = fs::remove_file(dest);
    bail!(
      "{}",
      transfer_error(&String::from_utf8_lossy(&output.stderr))
    );
  }
  let len = fs::metadata(dest).map(|meta| meta.len()).unwrap_or(0);
  if len == 0 {
    let _ = fs::remove_file(dest);
    bail!("downloaded file is empty");
  }
  Ok(())
}

fn replace_with(dest: &Path, source: &Path) -> Result<()> {
  if same_file(dest, source) {
    bail!("the new file is the binary being replaced");
  }
  let tmp = partial_path(dest);
  fs::copy(source, &tmp)
    .with_context(|| format!("copy {} to {}", source.display(), tmp.display()))?;
  if let Err(err) = swap_in(dest, &tmp) {
    let _ = fs::remove_file(&tmp);
    return Err(err);
  }
  Ok(())
}

fn partial_path(dest: &Path) -> PathBuf {
  let name = dest
    .file_name()
    .map(|name| name.to_string_lossy().into_owned())
    .unwrap_or_else(|| "ctxspan".to_string());
  dest.with_file_name(format!(".{name}.partial"))
}

fn swap_in(dest: &Path, tmp: &Path) -> Result<()> {
  mark_executable(tmp);
  clear_quarantine(tmp);
  let file_name = dest
    .file_name()
    .map(|name| name.to_string_lossy().into_owned())
    .context("binary name")?;
  let backup = dest.with_file_name(format!("{file_name}.old"));
  let _ = fs::remove_file(&backup);
  fs::rename(dest, &backup).with_context(|| format!("move {} aside", dest.display()))?;
  if let Err(err) = fs::rename(tmp, dest) {
    let _ = fs::rename(&backup, dest);
    return Err(err).context("replace the binary");
  }
  mark_executable(dest);
  clear_quarantine(dest);
  if fs::remove_file(&backup).is_err() {
    println!("previous binary left at {}", backup.display());
  }
  Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
  match (a.canonicalize(), b.canonicalize()) {
    (Ok(left), Ok(right)) => left == right,
    _ => false,
  }
}

fn mark_executable(path: &Path) {
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
      let mut perms = meta.permissions();
      perms.set_mode(perms.mode() | 0o755);
      let _ = fs::set_permissions(path, perms);
    }
  }
  #[cfg(not(unix))]
  {
    let _ = path;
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

#[cfg(test)]
mod tests {
  use super::{
    asset_names, fetch_error, is_proxy_auth, pick_asset, proxy_host, trusted_download_url, Asset,
  };

  #[test]
  fn release_file_matches_the_host() {
    assert_eq!(
      asset_names("macos", "aarch64").unwrap(),
      vec!["ctxspan-macos-aarch64"]
    );
    assert_eq!(
      asset_names("linux", "x86_64").unwrap(),
      vec!["ctxspan-linux-x86_64", "ctxspan-ubuntu-x86_64"]
    );
    assert_eq!(
      asset_names("windows", "x86_64").unwrap(),
      vec!["ctxspan-windows-x86_64.exe"]
    );
    assert!(asset_names("linux", "powerpc").is_err());
  }

  #[test]
  fn picks_the_first_published_name() {
    let assets = vec![
      asset(
        "ctxspan-ubuntu-x86_64",
        "https://github.com/e-sulimenko/ctxspan/releases/download/v1/ctxspan-ubuntu-x86_64",
      ),
      asset(
        "ctxspan-linux-x86_64",
        "https://github.com/e-sulimenko/ctxspan/releases/download/v1/ctxspan-linux-x86_64",
      ),
    ];
    let names = asset_names("linux", "x86_64").unwrap();
    let picked = pick_asset(&assets, &names).unwrap();
    assert_eq!(picked.name, "ctxspan-linux-x86_64");
  }

  #[test]
  fn a_proxy_407_is_not_a_missing_release() {
    let stderr = "curl: (22) The requested URL returned error: 407\n";
    assert!(is_proxy_auth(stderr));
    let message = fetch_error(stderr);
    assert!(message.contains("407"));
    assert!(message.contains(super::RELEASES));
    assert!(!message.contains("no published release"));
  }

  #[test]
  fn proxy_host_drops_userinfo() {
    assert_eq!(
      proxy_host("http://user:secret@proxy.corp:8080"),
      "proxy.corp:8080"
    );
  }

  #[test]
  fn rejects_an_untrusted_download_url() {
    assert!(!trusted_download_url(
      "http://github.com/e-sulimenko/ctxspan/x"
    ));
    assert!(!trusted_download_url("https://example.com/ctxspan"));
    let assets = vec![asset(
      "ctxspan-macos-aarch64",
      "https://example.com/ctxspan-macos-aarch64",
    )];
    let err = pick_asset(&assets, &["ctxspan-macos-aarch64"]).unwrap_err();
    assert!(err.to_string().contains("unexpected"));
  }

  fn asset(name: &str, url: &str) -> Asset {
    Asset {
      name: name.to_string(),
      browser_download_url: url.to_string(),
    }
  }
}
