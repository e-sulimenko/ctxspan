use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::store::GraphStore;

pub const GOLDEN_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct GoldenGraph {
  pub version: u32,
  #[serde(default)]
  pub description: Option<String>,
  #[serde(default)]
  pub nodes: Vec<GoldenNode>,
  pub edges: Vec<GoldenEdge>,
  #[serde(default)]
  pub options: GoldenOptions,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GoldenNode {
  pub id: String,
  #[serde(default)]
  pub kind: Option<String>,
  #[serde(default)]
  pub name: Option<String>,
  #[serde(default)]
  pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct GoldenEdge {
  pub src: String,
  pub dst: String,
  pub kind: String,
  #[serde(default = "default_min_confidence")]
  pub min_confidence: f32,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct GoldenOptions {
  #[serde(default = "default_true")]
  pub allow_extra_nodes: bool,
  #[serde(default = "default_true")]
  pub allow_extra_edges: bool,
  #[serde(default)]
  pub strict_nodes: bool,
}

impl Default for GoldenOptions {
  fn default() -> Self {
    Self {
      allow_extra_nodes: true,
      allow_extra_edges: true,
      strict_nodes: false,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
  pub passed: bool,
  pub errors: Vec<String>,
}

impl GoldenGraph {
  pub fn load(path: &Path) -> Result<Self> {
    let content =
      fs::read_to_string(path).with_context(|| format!("read golden file {}", path.display()))?;
    let graph: Self = serde_json::from_str(&content)
      .with_context(|| format!("parse golden JSON {}", path.display()))?;
    graph.validate()?;
    Ok(graph)
  }

  pub fn validate(&self) -> Result<()> {
    if self.version != GOLDEN_VERSION {
      bail!(
        "unsupported golden version {} (expected {GOLDEN_VERSION})",
        self.version
      );
    }
    Ok(())
  }

  pub fn check(&self, store: &GraphStore) -> Result<CheckReport> {
    let _ = &self.options;
    let mut errors = Vec::new();

    for edge in &self.edges {
      match store.get_edge(&edge.src, &edge.dst, &edge.kind)? {
        None => errors.push(format!(
          "missing edge: {} -[{}]-> {}",
          edge.src, edge.kind, edge.dst
        )),
        Some(confidence) if confidence + f32::EPSILON < edge.min_confidence => {
          errors.push(format!(
            "low confidence: {} -[{}]-> {} ({confidence} < {})",
            edge.src, edge.kind, edge.dst, edge.min_confidence
          ));
        }
        Some(_) => {}
      }
    }

    for node in &self.nodes {
      if store.get_node(&node.id)?.is_none() {
        errors.push(format!("missing node: {}", node.id));
      }
    }

    Ok(CheckReport {
      passed: errors.is_empty(),
      errors,
    })
  }
}

fn default_min_confidence() -> f32 {
  0.0
}

fn default_true() -> bool {
  true
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::{Edge, Node};
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_db_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
      "ctxspan-golden-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ))
  }

  fn sample_store() -> (std::path::PathBuf, GraphStore) {
    let path = temp_db_path();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "fn:demo::a".to_owned(),
              kind: "fn".to_owned(),
              name: Some("a".to_owned()),
              path: Some("src/lib.rs".to_owned()),
            },
            Node {
              id: "fn:demo::b".to_owned(),
              kind: "fn".to_owned(),
              name: Some("b".to_owned()),
              path: Some("src/lib.rs".to_owned()),
            },
          ],
          edges: vec![Edge {
            src: "fn:demo::a".to_owned(),
            dst: "fn:demo::b".to_owned(),
            kind: "CALLS".to_owned(),
            confidence: 0.9,
          }],
        },
        "test",
      )
      .unwrap();
    (path, store)
  }

  #[test]
  fn check_passes_when_edges_present() {
    let (path, store) = sample_store();
    let golden = GoldenGraph {
      version: 1,
      description: None,
      nodes: vec![GoldenNode {
        id: "fn:demo::a".to_owned(),
        kind: Some("fn".to_owned()),
        name: Some("a".to_owned()),
        path: Some("src/lib.rs".to_owned()),
      }],
      edges: vec![GoldenEdge {
        src: "fn:demo::a".to_owned(),
        dst: "fn:demo::b".to_owned(),
        kind: "CALLS".to_owned(),
        min_confidence: 0.8,
      }],
      options: GoldenOptions::default(),
    };

    let report = golden.check(&store).unwrap();
    assert!(report.passed);
    assert!(report.errors.is_empty());

    let _ = fs::remove_file(path);
  }

  #[test]
  fn check_fails_on_missing_edge() {
    let (path, store) = sample_store();
    let golden = GoldenGraph {
      version: 1,
      description: None,
      nodes: vec![],
      edges: vec![GoldenEdge {
        src: "fn:demo::x".to_owned(),
        dst: "fn:demo::y".to_owned(),
        kind: "CALLS".to_owned(),
        min_confidence: 0.0,
      }],
      options: GoldenOptions::default(),
    };

    let report = golden.check(&store).unwrap();
    assert!(!report.passed);
    assert!(report.errors[0].contains("missing edge"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn check_fails_on_low_confidence() {
    let (path, store) = sample_store();
    let golden = GoldenGraph {
      version: 1,
      description: None,
      nodes: vec![],
      edges: vec![GoldenEdge {
        src: "fn:demo::a".to_owned(),
        dst: "fn:demo::b".to_owned(),
        kind: "CALLS".to_owned(),
        min_confidence: 0.95,
      }],
      options: GoldenOptions::default(),
    };

    let report = golden.check(&store).unwrap();
    assert!(!report.passed);
    assert!(report.errors[0].contains("low confidence"));

    let _ = fs::remove_file(path);
  }

  #[test]
  fn check_fails_on_missing_node() {
    let (path, store) = sample_store();
    let golden = GoldenGraph {
      version: 1,
      description: None,
      nodes: vec![GoldenNode {
        id: "fn:demo::missing".to_owned(),
        kind: None,
        name: None,
        path: None,
      }],
      edges: vec![],
      options: GoldenOptions::default(),
    };

    let report = golden.check(&store).unwrap();
    assert!(!report.passed);
    assert!(report.errors[0].contains("missing node"));

    let _ = fs::remove_file(path);
  }
}
