use std::collections::HashSet;

/// Segments of a Rust path (without the leading `crate::` / `super::` / `self::`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustPath {
  pub segments: Vec<String>,
}

impl RustPath {
  pub fn from_segments(segments: Vec<String>) -> Self {
    Self { segments }
  }
}

/// Resolve a use-path relative to the current module within a crate.
pub fn resolve_in_crate(
  current_mod: &[String],
  path: &RustPath,
  first_segment: Option<&str>,
) -> Option<Vec<String>> {
  match first_segment {
    Some("crate") => Some(path.segments.clone()),
    Some("super") => resolve_super(current_mod, &path.segments),
    Some("self") => {
      let mut resolved = current_mod.to_vec();
      resolved.extend(path.segments.iter().cloned());
      Some(resolved)
    }
    Some(name) => {
      let mut resolved = vec![name.to_owned()];
      resolved.extend(path.segments.iter().cloned());
      Some(resolved)
    }
    None => {
      if path.segments.is_empty() {
        return None;
      }
      let mut resolved = current_mod.to_vec();
      resolved.extend(path.segments.iter().cloned());
      Some(resolved)
    }
  }
}

fn resolve_super(current_mod: &[String], tail: &[String]) -> Option<Vec<String>> {
  if current_mod.is_empty() && !tail.is_empty() {
    return None;
  }
  let up = current_mod.len().saturating_sub(1);
  let mut resolved = current_mod[..up].to_vec();
  resolved.extend(tail.iter().cloned());
  Some(resolved)
}

/// Candidate node ids for an import path (module and terminal symbol variants).
pub fn import_targets(crate_name: &str, mod_segments: &[String]) -> Vec<(String, String)> {
  let mut targets = Vec::new();
  if mod_segments.is_empty() {
    targets.push(("mod".to_owned(), format!("mod:{crate_name}")));
    return targets;
  }

  for i in 0..mod_segments.len() {
    let mod_path = mod_segments[..=i].to_vec();
    targets.push(("mod".to_owned(), crate_mod_id(crate_name, &mod_path)));
  }

  let parent_mod = &mod_segments[..mod_segments.len() - 1];
  let symbol = mod_segments.last().cloned().unwrap_or_default();
  for kind in ["fn", "struct", "enum", "trait", "impl", "const"] {
    targets.push((
      kind.to_owned(),
      crate_symbol_id(kind, crate_name, parent_mod, &symbol),
    ));
  }

  targets
}

pub fn crate_mod_id(crate_name: &str, segments: &[String]) -> String {
  if segments.is_empty() {
    format!("mod:{crate_name}")
  } else {
    format!("mod:{crate_name}::{}", segments.join("::"))
  }
}

pub fn crate_symbol_id(
  kind: &str,
  crate_name: &str,
  mod_segments: &[String],
  name: &str,
) -> String {
  let mut path = crate_name.to_owned();
  for segment in mod_segments {
    path.push_str("::");
    path.push_str(segment);
  }
  if !mod_segments.is_empty() || !name.is_empty() {
    path.push_str("::");
  }
  path.push_str(name);
  format!("{kind}:{path}")
}

/// Keep only targets that exist in the indexed node set.
pub fn filter_existing_targets(
  candidates: Vec<(String, String)>,
  known_ids: &HashSet<String>,
) -> Vec<String> {
  candidates
    .into_iter()
    .filter(|(_, id)| known_ids.contains(id))
    .map(|(_, id)| id)
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn resolves_crate_and_super() {
    let current = vec!["child".to_owned()];
    let path = RustPath::from_segments(vec!["helper".to_owned()]);
    assert_eq!(
      resolve_in_crate(&current, &path, Some("crate")),
      Some(vec!["helper".to_owned()])
    );
    assert_eq!(
      resolve_in_crate(&current, &path, Some("super")),
      Some(vec!["helper".to_owned()])
    );
    assert_eq!(
      resolve_in_crate(&current, &path, Some("self")),
      Some(vec!["child".to_owned(), "helper".to_owned()])
    );
  }

  #[test]
  fn unqualified_path_resolves_from_crate_root() {
    let path = RustPath::from_segments(vec!["helper".to_owned()]);
    assert_eq!(
      resolve_in_crate(&[], &path, Some("child")),
      Some(vec!["child".to_owned(), "helper".to_owned()])
    );
  }
}
