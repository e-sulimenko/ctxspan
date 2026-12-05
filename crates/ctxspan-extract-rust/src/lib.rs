mod axum;
mod calls;
mod cargo;
mod imports;
mod module;
mod parse;
mod resolve;
mod symbols;

pub use axum::AxumRoutesExtractor;

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};

use crate::calls::{extract_calls, CallIndex};
use crate::imports::extract_imports;
use crate::module::{file_id, mod_id, mod_segments_from_file};
use crate::parse::parse_source;
use crate::symbols::{extract_symbols, CONFIDENCE};

#[derive(Debug, Default, Clone, Copy)]
pub struct RustExtractor;

impl Extractor for RustExtractor {
  fn name(&self) -> &str {
    "rust-core"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
      .cloned()
      .collect()
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());
    let crates = cargo::discover_crates(&repo_root)?;
    let rs_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
      .cloned()
      .collect();

    // Phase 1 — files, modules, symbols (independent per file).
    let phase1 = ctx.map_files(&rs_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let absolute = absolute
        .canonicalize()
        .with_context(|| format!("resolve {}", absolute.display()))?;
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let tree = parse_source(&source)?;

      let (crate_dir, crate_name) = cargo::crate_for_file(&absolute, &crates)
        .with_context(|| format!("no Cargo.toml found for {}", relative.display()))?;

      let mod_segments = match mod_segments_from_file(&crate_dir, &absolute) {
        Some(segments) => segments,
        None => return Ok(None),
      };
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let file_node_id = file_id(relative);
      let mod_node_id = mod_id(&crate_name, &mod_segments);

      let mut nodes = Vec::new();
      let mut edges = Vec::new();
      push_node(
        &mut nodes,
        Node {
          id: file_node_id.clone(),
          kind: "file".to_owned(),
          name: relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
          path: Some(file_path.clone()),
          line: Some(1),
        },
      );
      push_node(
        &mut nodes,
        Node {
          id: mod_node_id.clone(),
          kind: "mod".to_owned(),
          name: mod_segments
            .last()
            .cloned()
            .or_else(|| Some(crate_name.clone())),
          path: Some(file_path.clone()),
          line: Some(1),
        },
      );
      push_edge(
        &mut edges,
        Edge::new(file_node_id, mod_node_id.clone(), "DEFINES", CONFIDENCE),
      );

      let symbols = extract_symbols(
        &source,
        &tree,
        &crate_name,
        &mod_segments,
        &file_path,
        &mod_node_id,
      );
      for node in symbols.nodes {
        push_node(&mut nodes, node);
      }
      for edge in symbols.edges {
        push_edge(&mut edges, edge);
      }
      Ok(Some((nodes, edges, symbols.impl_fn_ids)))
    })?;

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut impl_fn_ids = HashSet::new();
    for part in phase1.into_iter().flatten() {
      let (part_nodes, part_edges, part_impl) = part;
      for node in part_nodes {
        push_node(&mut nodes, node);
      }
      for edge in part_edges {
        push_edge(&mut edges, edge);
      }
      impl_fn_ids.extend(part_impl);
    }

    let known_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .map(|n| n.id.clone())
      .chain(nodes.iter().map(|n| n.id.clone()))
      .collect();
    let quiet_ctx = ctx.clone().with_progress(None);

    // Phase 2 — imports against the seed + phase 1.
    let phase2 = quiet_ctx.map_files(&rs_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let absolute = absolute
        .canonicalize()
        .with_context(|| format!("resolve {}", absolute.display()))?;
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let tree = parse_source(&source)?;

      let (crate_dir, crate_name) = cargo::crate_for_file(&absolute, &crates)
        .with_context(|| format!("no Cargo.toml found for {}", relative.display()))?;
      let mod_segments = match mod_segments_from_file(&crate_dir, &absolute) {
        Some(segments) => segments,
        None => return Ok(Vec::new()),
      };
      let mod_node_id = mod_id(&crate_name, &mod_segments);

      let imports = extract_imports(
        &source,
        &tree,
        &crate_name,
        &mod_segments,
        &mod_node_id,
        &known_ids,
      );
      Ok(imports.edges)
    })?;
    for part in phase2 {
      for edge in part {
        push_edge(&mut edges, edge);
      }
    }

    let call_nodes: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .cloned()
      .chain(nodes.iter().cloned())
      .collect();
    let call_edges: Vec<Edge> = ctx
      .seed_edges
      .iter()
      .cloned()
      .chain(edges.iter().cloned())
      .collect();
    let call_index = CallIndex::build(&call_nodes, &call_edges, impl_fn_ids);

    // Phase 3 — CALLS against the full call index.
    let phase3 = quiet_ctx.map_files(&rs_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let absolute = absolute
        .canonicalize()
        .with_context(|| format!("resolve {}", absolute.display()))?;
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let tree = parse_source(&source)?;

      let (crate_dir, crate_name) = cargo::crate_for_file(&absolute, &crates)
        .with_context(|| format!("no Cargo.toml found for {}", relative.display()))?;
      let mod_segments = match mod_segments_from_file(&crate_dir, &absolute) {
        Some(segments) => segments,
        None => return Ok(Vec::new()),
      };
      let mod_node_id = mod_id(&crate_name, &mod_segments);

      let file_path = relative.to_string_lossy().replace('\\', "/");
      let mut part = Vec::new();
      for edge in extract_calls(
        &source,
        &tree,
        &crate_name,
        &mod_segments,
        &mod_node_id,
        &file_path,
        &call_index,
      ) {
        push_edge(&mut part, edge);
      }
      Ok(part)
    })?;
    for part in phase3 {
      for edge in part {
        push_edge(&mut edges, edge);
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if !nodes.iter().any(|n| n.id == node.id) {
    nodes.push(node);
  }
}

fn push_edge(edges: &mut Vec<Edge>, edge: Edge) {
  if !edges
    .iter()
    .any(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
  {
    edges.push(edge);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;
  use std::path::{Path, PathBuf};

  fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
  }

  fn extract_repo(files: &[(&str, &str)]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-extract-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    write(
      &tmp.join("Cargo.toml"),
      "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    for (rel, content) in files {
      write(&tmp.join(rel), content);
    }
    let ctx = ExtractContext::new(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
    );
    let result = RustExtractor.extract(&ctx).unwrap();
    let _ = fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn single_file_function() {
    let result = extract_repo(&[("src/lib.rs", "pub fn greet() {}")]);
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::greet"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "DEFINES" && e.src == "mod:demo" && e.dst == "fn:demo::greet" }));
  }

  #[test]
  fn imports_between_modules() {
    let result = extract_repo(&[
      (
        "src/lib.rs",
        "mod child;\npub fn parent() {}\nuse crate::child::helper;",
      ),
      ("src/child.rs", "pub fn helper() {}"),
    ]);
    assert!(result.nodes.iter().any(|n| n.id == "mod:demo::child"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:demo::child::helper"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:demo" && e.dst == "mod:demo::child" }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS" && e.src == "mod:demo" && e.dst == "fn:demo::child::helper"
    }));
  }

  #[test]
  fn external_use_creates_no_edge() {
    let result = extract_repo(&[("src/lib.rs", "use std::io;\npub fn f() {}")]);
    assert!(!result.edges.iter().any(|e| e.kind == "IMPORTS"));
  }

  #[test]
  fn calls_same_module() {
    let result = extract_repo(&[("src/lib.rs", "fn a() { b(); }\nfn b() {}")]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:demo::a" && e.dst == "fn:demo::b" }));
  }

  #[test]
  fn calls_via_import() {
    let result = extract_repo(&[
      (
        "src/lib.rs",
        "mod child;\nuse crate::child::helper;\nfn a() { helper(); }",
      ),
      ("src/child.rs", "pub fn helper() {}"),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:demo::a" && e.dst == "fn:demo::child::helper"
    }));
  }

  #[test]
  fn calls_explicit_crate_path() {
    let result = extract_repo(&[
      (
        "src/lib.rs",
        "mod child;\nfn a() { crate::child::helper(); }",
      ),
      ("src/child.rs", "pub fn helper() {}"),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:demo::a" && e.dst == "fn:demo::child::helper"
    }));
  }

  #[test]
  fn external_call_creates_no_edge() {
    let result = extract_repo(&[("src/lib.rs", "fn a() { std::mem::drop(1); }")]);
    assert!(!result.edges.iter().any(|e| e.kind == "CALLS"));
  }

  #[test]
  fn prelude_drop_does_not_call_impl_drop() {
    let result = extract_repo(&[(
      "src/lib.rs",
      "struct G;\nimpl Drop for G { fn drop(&mut self) {} }\nfn uses_drop() { drop(G); }",
    )]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:demo::G.drop" && n.name.as_deref() == Some("G.drop")));
    assert!(!result.nodes.iter().any(|n| n.id == "fn:demo::drop"));
    assert!(result.nodes.iter().any(|n| n.kind == "impl"));
    assert!(!result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:demo::uses_drop" && e.dst == "fn:demo::G.drop"
    }));
  }

  #[test]
  fn free_and_impl_drop_are_distinct_ids() {
    let result = extract_repo(&[(
      "src/lib.rs",
      "fn drop() {}\nstruct G;\nimpl Drop for G { fn drop(&mut self) {} }",
    )]);
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::drop"));
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::G.drop"));
  }

  #[test]
  fn impl_method_calls_free_fn() {
    let result = extract_repo(&[(
      "src/lib.rs",
      "fn helper() {}\nstruct S;\nimpl S { fn m(&self) { helper(); } }",
    )]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:demo::S.m" && e.dst == "fn:demo::helper" }));
  }

  #[test]
  fn free_fn_drop_still_resolves() {
    let result = extract_repo(&[("src/lib.rs", "fn drop() {}\nfn uses_drop() { drop(); }")]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:demo::uses_drop" && e.dst == "fn:demo::drop" }));
  }

  #[test]
  fn free_fn_helper_still_resolves() {
    let result = extract_repo(&[("src/lib.rs", "fn helper() {}\nfn uses() { helper(); }")]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:demo::uses" && e.dst == "fn:demo::helper" }));
  }

  #[test]
  fn unique_method_call_resolves() {
    let result = extract_repo(&[(
      "src/lib.rs",
      "struct S;\nimpl S { fn m(&self) {} }\nfn a() { S.m(); }",
    )]);
    assert!(result.nodes.iter().any(|n| n.id == "fn:demo::S.m"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:demo::a" && e.dst == "fn:demo::S.m" }));
  }

  #[test]
  fn unique_ufcs_method_call_resolves() {
    let result = extract_repo(&[(
      "src/lib.rs",
      "struct S;\nimpl S { fn m() {} }\nfn a() { S::m(); }",
    )]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:demo::a" && e.dst == "fn:demo::S.m" }));
  }

  #[test]
  fn ambiguous_method_name_creates_no_edge() {
    let result = extract_repo(&[(
      "src/lib.rs",
      "struct S;\nimpl S { fn m(&self) {} }\nstruct T;\nimpl T { fn m(&self) {} }\nfn a() { S.m(); }",
    )]);
    assert!(!result.edges.iter().any(|e| e.kind == "CALLS"));
  }

  #[test]
  fn smoke_graph_ai_workspace() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
      .parent()
      .unwrap()
      .parent()
      .unwrap()
      .to_path_buf();
    let ctx = ExtractContext::new(&repo_root, vec![PathBuf::from("crates/ctxspan/src/cli.rs")]);
    let result = RustExtractor.extract(&ctx).unwrap();
    assert!(!result.nodes.is_empty());
    assert!(result.nodes.iter().any(|n| n.kind == "fn"));
  }
}
