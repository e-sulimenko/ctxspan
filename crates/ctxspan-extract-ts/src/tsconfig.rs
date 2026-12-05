use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::ids::{normalize_relative_path, resolve_module_file, strip_ts_extension};

const MAX_EXTENDS_DEPTH: u32 = 3;

#[derive(Debug, Clone)]
struct PathMapping {
  pattern: String,
  targets: Vec<String>,
}

#[derive(Debug, Clone)]
struct ResolvedTsconfig {
  /// Repo-relative directory used as TypeScript `baseUrl`.
  base_url_root: String,
  paths: Vec<PathMapping>,
}

pub struct TsconfigIndex {
  repo_root: PathBuf,
  cache: Mutex<HashMap<PathBuf, Option<ResolvedTsconfig>>>,
}

impl TsconfigIndex {
  pub fn new(repo_root: PathBuf) -> Self {
    Self {
      repo_root,
      cache: Mutex::new(HashMap::new()),
    }
  }

  pub fn resolve_alias(
    &self,
    file_path: &str,
    specifier: &str,
    indexed_files: &[PathBuf],
  ) -> Option<String> {
    let tsconfig_path = nearest_tsconfig(&self.repo_root, file_path)?;
    let resolved = self.load(&tsconfig_path, 0)?;
    apply_paths(&resolved, specifier, indexed_files)
  }

  fn load(&self, abs_path: &Path, depth: u32) -> Option<ResolvedTsconfig> {
    if let Some(cached) = self
      .cache
      .lock()
      .ok()
      .and_then(|cache| cache.get(abs_path).cloned())
    {
      return cached;
    }
    let loaded = self.load_uncached(abs_path, depth);
    if let Ok(mut cache) = self.cache.lock() {
      cache.insert(abs_path.to_path_buf(), loaded.clone());
    }
    loaded
  }

  fn load_uncached(&self, abs_path: &Path, depth: u32) -> Option<ResolvedTsconfig> {
    let raw = fs::read_to_string(abs_path).ok()?;
    let stripped = strip_jsonc(&raw);
    let value: serde_json::Value = serde_json::from_str(&stripped).ok()?;
    let tsconfig_dir = repo_relative_dir(&self.repo_root, abs_path)?;

    let parent = if depth < MAX_EXTENDS_DEPTH {
      extends_specs(&value)
        .into_iter()
        .filter_map(|spec| resolve_extends_path(abs_path, &spec))
        .find_map(|parent_path| self.load(&parent_path, depth + 1))
    } else {
      None
    };

    Some(merge_config(parent, &tsconfig_dir, &value))
  }
}

fn nearest_tsconfig(repo_root: &Path, file_path: &str) -> Option<PathBuf> {
  let mut dir = Path::new(file_path)
    .parent()
    .map(|p| p.to_path_buf())
    .unwrap_or_else(|| PathBuf::from(""));

  loop {
    let candidate = if dir.as_os_str().is_empty() {
      repo_root.join("tsconfig.json")
    } else {
      repo_root.join(&dir).join("tsconfig.json")
    };
    if candidate.is_file() {
      return Some(candidate);
    }
    if dir.as_os_str().is_empty() {
      return None;
    }
    dir = dir
      .parent()
      .map(|p| p.to_path_buf())
      .unwrap_or_else(PathBuf::new);
  }
}

fn repo_relative_dir(repo_root: &Path, tsconfig_abs: &Path) -> Option<String> {
  let rel = tsconfig_abs.strip_prefix(repo_root).ok()?;
  let rel = rel.to_string_lossy().replace('\\', "/");
  let dir = Path::new(&rel)
    .parent()
    .map(|p| p.to_string_lossy().replace('\\', "/"))
    .unwrap_or_default();
  Some(dir)
}

fn extends_specs(value: &serde_json::Value) -> Vec<String> {
  match value.get("extends") {
    Some(serde_json::Value::String(s)) => vec![s.clone()],
    Some(serde_json::Value::Array(items)) => items
      .iter()
      .filter_map(|v| v.as_str().map(str::to_owned))
      .collect(),
    _ => Vec::new(),
  }
}

fn resolve_extends_path(from_tsconfig: &Path, spec: &str) -> Option<PathBuf> {
  if !(spec.starts_with("./") || spec.starts_with("../")) {
    return None;
  }
  let dir = from_tsconfig.parent()?;
  let mut path = dir.join(spec);
  if path.extension().is_none() {
    path.set_extension("json");
  }
  if path.is_file() {
    Some(path)
  } else {
    None
  }
}

fn merge_config(
  parent: Option<ResolvedTsconfig>,
  tsconfig_dir: &str,
  value: &serde_json::Value,
) -> ResolvedTsconfig {
  let options = value.get("compilerOptions");
  let child_base_url = options
    .and_then(|o| o.get("baseUrl"))
    .and_then(|v| v.as_str());
  let child_paths = options.and_then(|o| o.get("paths")).and_then(parse_paths);

  let base_url_root = if let Some(base) = child_base_url {
    join_repo_relative(tsconfig_dir, base)
  } else if let Some(parent) = parent.as_ref() {
    parent.base_url_root.clone()
  } else {
    join_repo_relative(tsconfig_dir, ".")
  };

  let paths = if let Some(paths) = child_paths {
    paths
  } else {
    parent.map(|p| p.paths).unwrap_or_default()
  };

  ResolvedTsconfig {
    base_url_root,
    paths,
  }
}

fn parse_paths(value: &serde_json::Value) -> Option<Vec<PathMapping>> {
  let obj = value.as_object()?;
  let mut mappings = Vec::new();
  for (pattern, targets) in obj {
    if pattern == "*" || pattern.chars().filter(|c| *c == '*').count() > 1 {
      continue;
    }
    let targets = match targets {
      serde_json::Value::Array(items) => items
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect::<Vec<_>>(),
      serde_json::Value::String(s) => vec![s.clone()],
      _ => continue,
    };
    if targets.is_empty() {
      continue;
    }
    mappings.push(PathMapping {
      pattern: pattern.clone(),
      targets,
    });
  }
  Some(mappings)
}

fn apply_paths(
  resolved: &ResolvedTsconfig,
  specifier: &str,
  indexed_files: &[PathBuf],
) -> Option<String> {
  let mut matches: Vec<&PathMapping> = resolved
    .paths
    .iter()
    .filter(|m| match_pattern(&m.pattern, specifier).is_some())
    .collect();
  matches.sort_by_key(|m| std::cmp::Reverse(m.pattern.len()));
  let mapping = matches.first()?;
  let capture = match_pattern(&mapping.pattern, specifier)?;
  for target in &mapping.targets {
    let substituted = substitute(target, &capture);
    let module_path =
      strip_ts_extension(&join_repo_relative(&resolved.base_url_root, &substituted));
    if resolve_module_file(&module_path, indexed_files).is_some() {
      return Some(module_path);
    }
  }
  None
}

fn match_pattern(pattern: &str, specifier: &str) -> Option<String> {
  if let Some(star) = pattern.find('*') {
    let prefix = &pattern[..star];
    let suffix = &pattern[star + 1..];
    if specifier.len() >= prefix.len() + suffix.len()
      && specifier.starts_with(prefix)
      && specifier.ends_with(suffix)
    {
      let end = specifier.len() - suffix.len();
      return Some(specifier[prefix.len()..end].to_owned());
    }
    None
  } else if pattern == specifier {
    Some(String::new())
  } else {
    None
  }
}

fn substitute(target: &str, capture: &str) -> String {
  if let Some(star) = target.find('*') {
    format!("{}{}{}", &target[..star], capture, &target[star + 1..])
  } else {
    target.to_owned()
  }
}

fn join_repo_relative(base: &str, rel: &str) -> String {
  if base.is_empty() {
    normalize_relative_path(rel)
  } else {
    normalize_relative_path(&format!("{base}/{rel}"))
  }
}

pub fn strip_jsonc(input: &str) -> String {
  strip_trailing_commas(&strip_comments(input))
}

fn strip_comments(input: &str) -> String {
  let chars: Vec<char> = input.chars().collect();
  let mut out = String::with_capacity(input.len());
  let mut i = 0;
  let mut in_string = false;
  let mut escaped = false;
  while i < chars.len() {
    let c = chars[i];
    if in_string {
      out.push(c);
      if escaped {
        escaped = false;
      } else if c == '\\' {
        escaped = true;
      } else if c == '"' {
        in_string = false;
      }
      i += 1;
      continue;
    }
    if c == '"' {
      in_string = true;
      out.push(c);
      i += 1;
      continue;
    }
    if c == '/' && i + 1 < chars.len() {
      match chars[i + 1] {
        '/' => {
          i += 2;
          while i < chars.len() && chars[i] != '\n' {
            i += 1;
          }
          continue;
        }
        '*' => {
          i += 2;
          while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
            i += 1;
          }
          i = i.saturating_add(2).min(chars.len());
          continue;
        }
        _ => {}
      }
    }
    out.push(c);
    i += 1;
  }
  out
}

fn strip_trailing_commas(input: &str) -> String {
  let chars: Vec<char> = input.chars().collect();
  let mut out = String::with_capacity(input.len());
  let mut i = 0;
  let mut in_string = false;
  let mut escaped = false;
  while i < chars.len() {
    let c = chars[i];
    if in_string {
      out.push(c);
      if escaped {
        escaped = false;
      } else if c == '\\' {
        escaped = true;
      } else if c == '"' {
        in_string = false;
      }
      i += 1;
      continue;
    }
    if c == '"' {
      in_string = true;
      out.push(c);
      i += 1;
      continue;
    }
    if c == ',' {
      let mut j = i + 1;
      while j < chars.len() && chars[j].is_whitespace() {
        j += 1;
      }
      if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
        i += 1;
        continue;
      }
    }
    out.push(c);
    i += 1;
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn mapping(pattern: &str, targets: &[&str]) -> PathMapping {
    PathMapping {
      pattern: pattern.to_owned(),
      targets: targets.iter().map(|s| (*s).to_owned()).collect(),
    }
  }

  fn resolved(base: &str, paths: Vec<PathMapping>) -> ResolvedTsconfig {
    ResolvedTsconfig {
      base_url_root: base.to_owned(),
      paths,
    }
  }

  #[test]
  fn alias_star_maps_to_src() {
    let cfg = resolved(".", vec![mapping("@/*", &["src/*"])]);
    let indexed = vec![PathBuf::from("src/api/util.ts")];
    assert_eq!(
      apply_paths(&cfg, "@/api/util", &indexed).as_deref(),
      Some("src/api/util")
    );
  }

  #[test]
  fn longest_prefix_wins() {
    let cfg = resolved(
      ".",
      vec![
        mapping("@/*", &["src/*"]),
        mapping("@/components/*", &["src/ui/*"]),
      ],
    );
    let indexed = vec![
      PathBuf::from("src/ui/Button.ts"),
      PathBuf::from("src/components/Button.ts"),
    ];
    assert_eq!(
      apply_paths(&cfg, "@/components/Button", &indexed).as_deref(),
      Some("src/ui/Button")
    );
  }

  #[test]
  fn unknown_alias_is_none() {
    let cfg = resolved(".", vec![mapping("@/*", &["src/*"])]);
    let indexed = vec![PathBuf::from("src/api/util.ts")];
    assert!(apply_paths(&cfg, "pg", &indexed).is_none());
    assert!(apply_paths(&cfg, "@/missing", &indexed).is_none());
  }

  #[test]
  fn jsonc_strips_comments_and_trailing_commas() {
    let raw = r#"{
      // comment
      "compilerOptions": {
        "baseUrl": ".",
        "paths": { "@/*": ["src/*"], },
      },
    }"#;
    let stripped = strip_jsonc(raw);
    let value: serde_json::Value = serde_json::from_str(&stripped).unwrap();
    assert_eq!(
      value["compilerOptions"]["paths"]["@/*"][0].as_str(),
      Some("src/*")
    );
  }

  #[test]
  fn match_exact_pattern() {
    assert_eq!(match_pattern("@lib", "@lib").as_deref(), Some(""));
    assert!(match_pattern("@lib", "@lib/x").is_none());
  }
}
