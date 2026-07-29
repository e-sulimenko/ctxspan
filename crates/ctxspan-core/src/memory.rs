use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{bail, Result};
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;
use petgraph::Direction;

use crate::graph::{Edge, Node};
use crate::store::GraphStore;

pub const DEFAULT_NEIGHBORS_DEPTH: usize = 2;
pub const MAX_NEIGHBORS_DEPTH: usize = 5;

const EXCLUDED_DEFAULT_KIND: &str = "DEFINES";

#[derive(Debug, Clone, PartialEq)]
pub struct EdgeWeight {
  pub kind: String,
  pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubgraphEdge {
  pub src: String,
  pub dst: String,
  pub kind: String,
  pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NeighborsSubgraph {
  pub nodes: Vec<Node>,
  pub edges: Vec<SubgraphEdge>,
  pub partial: bool,
}

pub struct MemoryGraph {
  graph: DiGraph<String, EdgeWeight>,
  index: HashMap<String, NodeIndex>,
  nodes: HashMap<String, Node>,
}

impl MemoryGraph {
  pub fn from_store(store: &GraphStore) -> Result<Self> {
    let mut memory = Self {
      graph: DiGraph::new(),
      index: HashMap::new(),
      nodes: HashMap::new(),
    };

    for node in store.all_nodes()? {
      memory.insert_node(node);
    }

    for edge in store.all_edges()? {
      memory.insert_edge(edge);
    }

    Ok(memory)
  }

  pub fn from_parts(nodes: Vec<Node>, edges: Vec<Edge>) -> Self {
    let mut memory = Self {
      graph: DiGraph::new(),
      index: HashMap::new(),
      nodes: HashMap::new(),
    };
    for node in nodes {
      memory.insert_node(node);
    }
    for edge in edges {
      memory.insert_edge(edge);
    }
    memory
  }

  fn insert_node(&mut self, node: Node) {
    if self.index.contains_key(&node.id) {
      return;
    }
    let idx = self.graph.add_node(node.id.clone());
    self.index.insert(node.id.clone(), idx);
    self.nodes.insert(node.id.clone(), node);
  }

  fn insert_edge(&mut self, edge: Edge) {
    let Some(&src_idx) = self.index.get(&edge.src) else {
      return;
    };
    let Some(&dst_idx) = self.index.get(&edge.dst) else {
      return;
    };
    self.graph.add_edge(
      src_idx,
      dst_idx,
      EdgeWeight {
        kind: edge.kind,
        confidence: edge.confidence,
      },
    );
  }

  pub fn neighbors(
    &self,
    start_id: &str,
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
  ) -> Result<NeighborsSubgraph> {
    if depth > MAX_NEIGHBORS_DEPTH {
      bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
    }

    let Some(&start_idx) = self.index.get(start_id) else {
      return Ok(NeighborsSubgraph {
        nodes: Vec::new(),
        edges: Vec::new(),
        partial: false,
      });
    };

    let mut visited: HashMap<NodeIndex, usize> = HashMap::new();
    let mut queue = VecDeque::new();
    visited.insert(start_idx, 0);
    queue.push_back((start_idx, 0));

    let mut partial = false;

    while let Some((current, hop)) = queue.pop_front() {
      if hop >= depth {
        continue;
      }

      for edge_idx in self
        .graph
        .edges_directed(current, Direction::Outgoing)
        .chain(self.graph.edges_directed(current, Direction::Incoming))
      {
        let weight = edge_idx.weight();
        if !edge_kind_allowed(&weight.kind, edge_kinds) {
          continue;
        }

        let (src_idx, dst_idx) = (edge_idx.source(), edge_idx.target());
        let neighbor_idx = if src_idx == current {
          dst_idx
        } else {
          src_idx
        };

        let next_hop = hop + 1;
        if visited.contains_key(&neighbor_idx) {
          continue;
        }

        if visited.len() >= node_limit {
          partial = true;
          continue;
        }

        visited.insert(neighbor_idx, next_hop);
        if next_hop < depth {
          queue.push_back((neighbor_idx, next_hop));
        }
      }
    }

    if visited.len() > node_limit {
      partial = true;
    }

    let included: HashSet<NodeIndex> = visited.keys().copied().collect();
    let mut nodes: Vec<Node> = included
      .iter()
      .filter_map(|idx| self.graph.node_weight(*idx))
      .filter_map(|id| self.nodes.get(id).cloned())
      .collect();
    nodes.sort_by(|a, b| a.id.cmp(&b.id));

    let mut edges = Vec::new();
    for edge_idx in self.graph.edge_indices() {
      let src_idx = self.graph.edge_endpoints(edge_idx).unwrap().0;
      let dst_idx = self.graph.edge_endpoints(edge_idx).unwrap().1;
      if !included.contains(&src_idx) || !included.contains(&dst_idx) {
        continue;
      }
      let weight = &self.graph[edge_idx];
      if !edge_kind_allowed(&weight.kind, edge_kinds) {
        continue;
      }
      let src = self.graph[src_idx].clone();
      let dst = self.graph[dst_idx].clone();
      edges.push(SubgraphEdge {
        src,
        dst,
        kind: weight.kind.clone(),
        confidence: weight.confidence,
      });
    }
    edges.sort_by(|a, b| (&a.src, &a.dst, &a.kind).cmp(&(&b.src, &b.dst, &b.kind)));

    Ok(NeighborsSubgraph {
      nodes,
      edges,
      partial,
    })
  }
}

fn edge_kind_allowed(kind: &str, edge_kinds: Option<&HashSet<String>>) -> bool {
  match edge_kinds {
    Some(allowed) => allowed.contains(kind),
    None => kind != EXCLUDED_DEFAULT_KIND,
  }
}

pub fn effective_edge_kinds(edge_kinds: Option<Vec<String>>) -> (Vec<String>, Option<HashSet<String>>) {
  match edge_kinds {
    Some(list) if list.is_empty() => (default_edge_kind_labels(), None),
    Some(list) => {
      let labels = list.clone();
      (labels, Some(list.into_iter().collect()))
    }
    None => (default_edge_kind_labels(), None),
  }
}

fn default_edge_kind_labels() -> Vec<String> {
  vec![
    "CALLS".to_owned(),
    "IMPORTS".to_owned(),
    "REFERENCES".to_owned(),
    "IMPLEMENTS".to_owned(),
  ]
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn chain_graph() -> MemoryGraph {
    MemoryGraph::from_parts(
      vec![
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
        Node {
          id: "fn:demo::c".to_owned(),
          kind: "fn".to_owned(),
          name: Some("c".to_owned()),
          path: Some("src/lib.rs".to_owned()),
        },
        Node {
          id: "mod:demo".to_owned(),
          kind: "mod".to_owned(),
          name: Some("demo".to_owned()),
          path: Some("src/lib.rs".to_owned()),
        },
      ],
      vec![
        Edge {
          src: "fn:demo::a".to_owned(),
          dst: "fn:demo::b".to_owned(),
          kind: "CALLS".to_owned(),
          confidence: 0.9,
        },
        Edge {
          src: "fn:demo::b".to_owned(),
          dst: "fn:demo::c".to_owned(),
          kind: "CALLS".to_owned(),
          confidence: 0.9,
        },
        Edge {
          src: "mod:demo".to_owned(),
          dst: "fn:demo::a".to_owned(),
          kind: "DEFINES".to_owned(),
          confidence: 1.0,
        },
        Edge {
          src: "mod:demo".to_owned(),
          dst: "fn:demo::b".to_owned(),
          kind: "IMPORTS".to_owned(),
          confidence: 0.95,
        },
      ],
    )
  }

  #[test]
  fn depth_two_includes_chain_end() {
    let graph = chain_graph();
    let result = graph
      .neighbors("fn:demo::a", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("fn:demo::a"));
    assert!(ids.contains("fn:demo::b"));
    assert!(ids.contains("fn:demo::c"));
    assert!(!result.partial);
  }

  #[test]
  fn filters_edge_kinds() {
    let graph = chain_graph();
    let kinds: HashSet<String> = ["CALLS".to_owned()].into_iter().collect();
    let result = graph
      .neighbors("fn:demo::b", 1, Some(&kinds), 50)
      .unwrap();
    assert!(result.edges.iter().all(|e| e.kind == "CALLS"));
    assert!(!result.edges.iter().any(|e| e.kind == "IMPORTS"));
  }

  #[test]
  fn node_limit_sets_partial() {
    let graph = chain_graph();
    let result = graph
      .neighbors("fn:demo::a", 2, None, 2)
      .unwrap();
    assert!(result.partial);
    assert!(result.nodes.len() <= 2);
  }

  #[test]
  fn from_store_roundtrip() {
    let path = std::env::temp_dir().join(format!(
      "ctxspan-memory-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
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
              path: None,
            },
            Node {
              id: "fn:demo::b".to_owned(),
              kind: "fn".to_owned(),
              name: Some("b".to_owned()),
              path: None,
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

    let memory = MemoryGraph::from_store(&store).unwrap();
    let result = memory.neighbors("fn:demo::a", 1, None, 50).unwrap();
    assert_eq!(result.nodes.len(), 2);

    let _ = fs::remove_file(path);
  }
}
