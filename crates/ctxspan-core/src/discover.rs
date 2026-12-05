use std::path::{Path, PathBuf};

use anyhow::Result;
use ignore::gitignore::GitignoreBuilder;
use ignore::WalkBuilder;

/// Discover `.rs` files under `repo_root`, respecting `.gitignore` and `extra_ignore` patterns.
///
/// Returns paths relative to `repo_root`, sorted for deterministic output.
pub fn rust_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  discover_by_extension(repo_root, extra_ignore, "rs")
}

/// Discover `.sql` files under `repo_root`, respecting `.gitignore` and `extra_ignore` patterns.
pub fn sql_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  discover_by_extension(repo_root, extra_ignore, "sql")
}

/// Discover TypeScript/JavaScript source files under `repo_root`.
pub fn typescript_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  let mut files = Vec::new();
  for ext in ["ts", "tsx", "js", "jsx", "mjs", "cjs"] {
    files.extend(discover_by_extension(repo_root, extra_ignore, ext)?);
  }
  files.sort();
  files.dedup();
  Ok(files)
}

/// Discover GraphQL schema files (`.graphql`, `.gql`) under `repo_root`.
pub fn graphql_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  let mut files = Vec::new();
  for ext in ["graphql", "gql"] {
    files.extend(discover_by_extension(repo_root, extra_ignore, ext)?);
  }
  files.sort();
  files.dedup();
  Ok(files)
}

/// Discover Prisma schema files (`.prisma`) under `repo_root`.
pub fn prisma_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  discover_by_extension(repo_root, extra_ignore, "prisma")
}

/// Discover `.env.example` files under `repo_root` (by basename).
pub fn env_example_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  let repo_root = repo_root
    .canonicalize()
    .unwrap_or_else(|_| repo_root.to_path_buf());

  let mut custom_ignore_builder = GitignoreBuilder::new(&repo_root);
  for pattern in extra_ignore {
    custom_ignore_builder.add_line(None, pattern)?;
  }
  let custom_ignore = custom_ignore_builder.build()?;

  let mut builder = WalkBuilder::new(&repo_root);
  builder
    .git_ignore(true)
    .git_global(true)
    .git_exclude(true)
    .hidden(false)
    .follow_links(false)
    .require_git(false);

  let mut files = Vec::new();
  for entry in builder.build() {
    let entry = match entry {
      Ok(entry) => entry,
      Err(_) => continue,
    };

    let path = entry.path();
    let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
    if custom_ignore
      .matched_path_or_any_parents(path, is_dir)
      .is_ignore()
    {
      continue;
    }

    if !entry.file_type().is_some_and(|ft| ft.is_file()) {
      continue;
    }

    if path.file_name().and_then(|n| n.to_str()) != Some(".env.example") {
      continue;
    }

    let relative = path.strip_prefix(&repo_root).unwrap_or(path).to_path_buf();
    files.push(relative);
  }

  files.sort();
  Ok(files)
}

fn discover_by_extension(
  repo_root: &Path,
  extra_ignore: &[String],
  extension: &str,
) -> Result<Vec<PathBuf>> {
  discover_with(repo_root, extra_ignore, |path| {
    path.extension().is_some_and(|ext| ext == extension)
  })
}

/// All extensions the indexer cares about, plus `.env.example`, in one tree walk.
///
/// `plan` used to walk the repository six times; one `WalkBuilder` returns the
/// same sorted set.
pub const SOURCE_EXTENSIONS: &[&str] = &[
  "rs", "sql", "ts", "tsx", "js", "jsx", "mjs", "cjs", "graphql", "gql", "prisma",
];

pub fn all_source_files(repo_root: &Path, extra_ignore: &[String]) -> Result<Vec<PathBuf>> {
  discover_with(repo_root, extra_ignore, |path| {
    let by_ext = path
      .extension()
      .and_then(|ext| ext.to_str())
      .is_some_and(|ext| SOURCE_EXTENSIONS.contains(&ext));
    by_ext || path.file_name().and_then(|n| n.to_str()) == Some(".env.example")
  })
}

fn discover_with(
  repo_root: &Path,
  extra_ignore: &[String],
  keep: impl Fn(&Path) -> bool,
) -> Result<Vec<PathBuf>> {
  let repo_root = repo_root
    .canonicalize()
    .unwrap_or_else(|_| repo_root.to_path_buf());

  let mut custom_ignore_builder = GitignoreBuilder::new(&repo_root);
  for pattern in extra_ignore {
    custom_ignore_builder.add_line(None, pattern)?;
  }
  let custom_ignore = custom_ignore_builder.build()?;

  let mut builder = WalkBuilder::new(&repo_root);
  builder
    .git_ignore(true)
    .git_global(true)
    .git_exclude(true)
    .hidden(false)
    .follow_links(false)
    .require_git(false);

  let mut files = Vec::new();
  for entry in builder.build() {
    let entry = match entry {
      Ok(entry) => entry,
      Err(_) => continue,
    };

    let path = entry.path();
    let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
    if custom_ignore
      .matched_path_or_any_parents(path, is_dir)
      .is_ignore()
    {
      continue;
    }

    if !entry.file_type().is_some_and(|ft| ft.is_file()) {
      continue;
    }

    if !keep(path) {
      continue;
    }

    let relative = path.strip_prefix(&repo_root).unwrap_or(path).to_path_buf();
    files.push(relative);
  }

  files.sort();
  files.dedup();
  Ok(files)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
  }

  #[test]
  fn ignores_target_directory() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-target-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(&tmp.join("src/a.rs"), "fn a() {}\n");
    write_file(&tmp.join("target/x.rs"), "fn x() {}\n");

    let files = rust_files(&tmp, &["target/".to_owned()]).unwrap();
    assert_eq!(files, vec![PathBuf::from("src/a.rs")]);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn respects_gitignore() {
    let tmp =
      std::env::temp_dir().join(format!("ctxspan-discover-gitignore-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(&tmp.join("src/kept.rs"), "fn kept() {}\n");
    write_file(&tmp.join("src/ignored.rs"), "fn ignored() {}\n");
    write_file(&tmp.join(".gitignore"), "src/ignored.rs\n");

    let files = rust_files(&tmp, &[]).unwrap();
    assert_eq!(files, vec![PathBuf::from("src/kept.rs")]);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn ignores_ctxspan_directory() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-ctxspan-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(&tmp.join("src/a.rs"), "fn a() {}\n");
    write_file(&tmp.join(".ctxspan/cache.rs"), "fn cache() {}\n");

    let files = rust_files(&tmp, &[".ctxspan/".to_owned()]).unwrap();
    assert_eq!(files, vec![PathBuf::from("src/a.rs")]);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn discovers_sql_files() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-sql-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(&tmp.join("migrations/001.sql"), "CREATE TABLE t (id INT);");
    write_file(&tmp.join("src/main.rs"), "fn main() {}");

    let files = sql_files(&tmp, &[]).unwrap();
    assert_eq!(files, vec![PathBuf::from("migrations/001.sql")]);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn discovers_typescript_files() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-ts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(
      &tmp.join("src/api/users.ts"),
      "export function createUser() {}\n",
    );
    write_file(
      &tmp.join("node_modules/pkg/index.ts"),
      "export function ignored() {}\n",
    );

    let files = typescript_files(&tmp, &["**/node_modules/".to_owned()]).unwrap();
    assert_eq!(files, vec![PathBuf::from("src/api/users.ts")]);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn discovers_graphql_files() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-gql-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(
      &tmp.join("schema.graphql"),
      "type Query { users: [User!]! }\n",
    );
    write_file(&tmp.join("src/extra.gql"), "type User { id: ID }\n");
    write_file(&tmp.join("src/main.rs"), "fn main() {}\n");

    let files = graphql_files(&tmp, &[]).unwrap();
    assert_eq!(
      files,
      vec![
        PathBuf::from("schema.graphql"),
        PathBuf::from("src/extra.gql"),
      ]
    );

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn discovers_prisma_files() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-prisma-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(
      &tmp.join("prisma/schema.prisma"),
      "model User { id Int @id }\n",
    );
    write_file(&tmp.join("src/main.rs"), "fn main() {}\n");

    let files = prisma_files(&tmp, &[]).unwrap();
    assert_eq!(files, vec![PathBuf::from("prisma/schema.prisma")]);

    let _ = fs::remove_dir_all(&tmp);
  }

  #[test]
  fn discovers_env_example_files() {
    let tmp = std::env::temp_dir().join(format!("ctxspan-discover-env-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write_file(&tmp.join(".env.example"), "JWT_SECRET=changeme\n");
    write_file(&tmp.join("apps/api/.env.example"), "PORT=3000\n");
    write_file(&tmp.join(".env"), "JWT_SECRET=secret\n");

    let files = env_example_files(&tmp, &[]).unwrap();
    assert_eq!(
      files,
      vec![
        PathBuf::from(".env.example"),
        PathBuf::from("apps/api/.env.example"),
      ]
    );

    let _ = fs::remove_dir_all(&tmp);
  }
}
