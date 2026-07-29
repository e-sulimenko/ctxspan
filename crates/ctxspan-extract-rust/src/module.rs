use std::path::{Component, Path};

/// Module path segments after the crate name (empty = crate root module).
pub fn mod_segments_from_file(crate_dir: &Path, file: &Path) -> Option<Vec<String>> {
  let rel = file.strip_prefix(crate_dir).ok()?;
  let mut segments: Vec<String> = rel
    .components()
    .filter_map(|c| match c {
      Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
      _ => None,
    })
    .collect();

  if segments.first().map(|s| s.as_str()) == Some("src") {
    segments.remove(0);

    if segments == ["lib.rs"] || segments == ["main.rs"] {
      return Some(Vec::new());
    }

    if segments.is_empty() {
      return None;
    }

    if segments.last().map(|s| s.as_str()) == Some("mod.rs") {
      segments.pop();
      return Some(segments);
    }

    if let Some(last) = segments.last_mut() {
      if let Some(stem) = last.strip_suffix(".rs") {
        *last = stem.to_owned();
      } else {
        return None;
      }
    }

    return Some(segments);
  }

  // Integration tests: `tests/foo.rs` (each file is its own binary root).
  if segments.first().map(|s| s.as_str()) == Some("tests") {
    if segments.len() != 2 {
      return None;
    }
    let stem = segments[1].strip_suffix(".rs")?;
    return Some(vec!["__tests__".to_owned(), stem.to_owned()]);
  }

  None
}

pub fn mod_id(crate_name: &str, segments: &[String]) -> String {
  if segments.is_empty() {
    return format!("mod:{crate_name}");
  }
  format!("mod:{crate_name}::{}", segments.join("::"))
}

pub fn symbol_id(kind: &str, crate_name: &str, mod_segments: &[String], name: &str) -> String {
  let mut path = crate_name.to_owned();
  for segment in mod_segments {
    path.push_str("::");
    path.push_str(segment);
  }
  path.push_str("::");
  path.push_str(name);
  format!("{kind}:{path}")
}

pub fn file_id(relative_path: &Path) -> String {
  let path = relative_path.to_string_lossy().replace('\\', "/");
  format!("file:{path}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn maps_standard_layout() {
    let crate_dir = Path::new("/repo/demo");
    assert_eq!(
      mod_segments_from_file(crate_dir, &Path::new("/repo/demo/src/lib.rs")),
      Some(vec![])
    );
    assert_eq!(
      mod_segments_from_file(crate_dir, &Path::new("/repo/demo/src/child.rs")),
      Some(vec!["child".to_owned()])
    );
    assert_eq!(
      mod_segments_from_file(crate_dir, &Path::new("/repo/demo/src/foo/mod.rs")),
      Some(vec!["foo".to_owned()])
    );
    assert_eq!(
      mod_segments_from_file(crate_dir, &Path::new("/repo/demo/src/foo/bar.rs")),
      Some(vec!["foo".to_owned(), "bar".to_owned()])
    );
    assert_eq!(
      mod_segments_from_file(crate_dir, &Path::new("/repo/demo/tests/golden.rs")),
      Some(vec!["__tests__".to_owned(), "golden".to_owned()])
    );
  }

  #[test]
  fn builds_ids() {
    assert_eq!(mod_id("demo", &[]), "mod:demo");
    assert_eq!(mod_id("demo", &["child".to_owned()]), "mod:demo::child");
    assert_eq!(
      symbol_id("fn", "demo", &[], "parent"),
      "fn:demo::parent"
    );
  }
}
