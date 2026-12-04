use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{bail, Result};
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;
use petgraph::Direction;

use crate::graph::{Edge, Node};
use crate::store::GraphStore;

pub const DEFAULT_NEIGHBORS_DEPTH: usize = 2;
pub const DEFAULT_BLAST_RADIUS_DEPTH: usize = 3;
pub const DEFAULT_ROUTE_TO_DATA_DEPTH: usize = 3;
pub const MAX_NEIGHBORS_DEPTH: usize = 5;

const EXCLUDED_DEFAULT_KIND: &str = "DEFINES";

#[derive(Debug, Clone, PartialEq)]
pub struct EdgeWeight {
  pub kind: String,
  pub confidence: f32,
  pub source_extractor: Option<String>,
  pub source_path: Option<String>,
  pub source_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubgraphEdge {
  pub src: String,
  pub dst: String,
  pub kind: String,
  pub confidence: f32,
  pub source_extractor: Option<String>,
  pub source_path: Option<String>,
  pub source_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NeighborsSubgraph {
  pub nodes: Vec<Node>,
  pub edges: Vec<SubgraphEdge>,
  pub partial: bool,
  /// Distinct neighbors seen after `node_limit` and left out of `nodes`.
  pub omitted: usize,
}

/// One strongly connected component. Nodes are stored graph nodes, or a
/// synthetic module id when `IMPORTS` collapsed to a module that is not stored.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CycleHit {
  pub nodes: Vec<Node>,
  pub edges: Vec<SubgraphEdge>,
  pub recursive: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CycleHits {
  pub cycles: Vec<CycleHit>,
  pub omitted_by_limit: usize,
}

/// One `fn` node and its `CALLS` degree. Degree zero is omitted before this is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HubHit {
  pub node: Node,
  pub degree: usize,
}

/// IMPORTS collapsed onto mod, pkg, crate, and file. `omitted_by_limit` counts modules left out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModuleGraph {
  pub nodes: Vec<Node>,
  pub edges: Vec<SubgraphEdge>,
  pub omitted_by_limit: usize,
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
        source_extractor: edge.source_extractor,
        source_path: edge.source_path,
        source_line: edge.source_line,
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
    self.walk(
      start_id,
      depth,
      edge_kinds,
      node_limit,
      &[Direction::Outgoing, Direction::Incoming],
    )
  }

  /// Incoming-only BFS toward dependents
  /// (READS/WRITES/CALLS/IMPORTS/EXTENDS/IMPLEMENTS/HANDLES/RENDERS/USES_HOOK/RESOLVES/PUBLISHES/CONSUMES/BINDS by default).
  pub fn blast_radius(
    &self,
    start_id: &str,
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
  ) -> Result<NeighborsSubgraph> {
    let default_kinds: HashSet<String> = default_blast_radius_kinds().into_iter().collect();
    let kinds = edge_kinds.unwrap_or(&default_kinds);
    self.walk(
      start_id,
      depth,
      Some(kinds),
      node_limit,
      &[Direction::Incoming],
    )
  }

  /// Outgoing BFS from a route or GraphQL operation (HANDLES/RESOLVES/CALLS/
  /// READS/WRITES/PUBLISHES/CONSUMES by default), merged with an incoming-only
  /// CALLS walk (UI component/hook/fn → route or gql). Incoming pass is
  /// CALLS-only — not HANDLES/READS/WRITES/RENDERS.
  pub fn route_to_data(
    &self,
    start_id: &str,
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
  ) -> Result<NeighborsSubgraph> {
    let default_kinds: HashSet<String> = default_route_to_data_kinds().into_iter().collect();
    let kinds = edge_kinds.unwrap_or(&default_kinds);
    let outgoing = self.walk(
      start_id,
      depth,
      Some(kinds),
      node_limit,
      &[Direction::Outgoing],
    )?;
    let incoming_kinds: HashSet<String> = ["CALLS".to_owned()].into_iter().collect();
    let incoming = self.walk(
      start_id,
      depth,
      Some(&incoming_kinds),
      node_limit,
      &[Direction::Incoming],
    )?;
    Ok(merge_subgraphs(outgoing, incoming))
  }

  fn walk(
    &self,
    start_id: &str,
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
    directions: &[Direction],
  ) -> Result<NeighborsSubgraph> {
    if depth > MAX_NEIGHBORS_DEPTH {
      bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
    }

    let Some(&start_idx) = self.index.get(start_id) else {
      return Ok(NeighborsSubgraph {
        nodes: Vec::new(),
        edges: Vec::new(),
        partial: false,
        omitted: 0,
      });
    };

    let mut visited: HashMap<NodeIndex, usize> = HashMap::new();
    let mut queue = VecDeque::new();
    visited.insert(start_idx, 0);
    queue.push_back((start_idx, 0));

    let mut partial = false;
    let mut omitted_ids: HashSet<NodeIndex> = HashSet::new();

    while let Some((current, hop)) = queue.pop_front() {
      if hop >= depth {
        continue;
      }

      for direction in directions {
        for edge_idx in self.graph.edges_directed(current, *direction) {
          let weight = edge_idx.weight();
          if !edge_kind_allowed(&weight.kind, edge_kinds) {
            continue;
          }

          let (src_idx, dst_idx) = (edge_idx.source(), edge_idx.target());
          let neighbor_idx = if src_idx == current { dst_idx } else { src_idx };

          let next_hop = hop + 1;
          if visited.contains_key(&neighbor_idx) {
            continue;
          }

          if visited.len() >= node_limit {
            partial = true;
            omitted_ids.insert(neighbor_idx);
            continue;
          }

          visited.insert(neighbor_idx, next_hop);
          if next_hop < depth {
            queue.push_back((neighbor_idx, next_hop));
          }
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
        source_extractor: weight.source_extractor.clone(),
        source_path: weight.source_path.clone(),
        source_line: weight.source_line,
      });
    }
    edges.sort_by(|a, b| (&a.src, &a.dst, &a.kind).cmp(&(&b.src, &b.dst, &b.kind)));

    Ok(NeighborsSubgraph {
      nodes,
      edges,
      partial,
      omitted: omitted_ids.len(),
    })
  }
}

#[path = "cycles.rs"]
mod cycles;

fn merge_subgraphs(a: NeighborsSubgraph, b: NeighborsSubgraph) -> NeighborsSubgraph {
  let mut seen_ids: HashSet<String> = a.nodes.iter().map(|n| n.id.clone()).collect();
  let mut nodes = a.nodes;
  for node in b.nodes {
    if seen_ids.insert(node.id.clone()) {
      nodes.push(node);
    }
  }
  nodes.sort_by(|x, y| x.id.cmp(&y.id));

  let mut seen_edges: HashSet<(String, String, String)> = a
    .edges
    .iter()
    .map(|e| (e.src.clone(), e.dst.clone(), e.kind.clone()))
    .collect();
  let mut edges = a.edges;
  for edge in b.edges {
    let key = (edge.src.clone(), edge.dst.clone(), edge.kind.clone());
    if seen_edges.insert(key) {
      edges.push(edge);
    }
  }
  edges.sort_by(|x, y| (&x.src, &x.dst, &x.kind).cmp(&(&y.src, &y.dst, &y.kind)));

  NeighborsSubgraph {
    nodes,
    edges,
    partial: a.partial || b.partial,
    omitted: a.omitted + b.omitted,
  }
}

fn edge_kind_allowed(kind: &str, edge_kinds: Option<&HashSet<String>>) -> bool {
  match edge_kinds {
    Some(allowed) => allowed.contains(kind),
    None => kind != EXCLUDED_DEFAULT_KIND,
  }
}

pub fn effective_edge_kinds(
  edge_kinds: Option<Vec<String>>,
) -> (Vec<String>, Option<HashSet<String>>) {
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
    "EXTENDS".to_owned(),
  ]
}

pub fn default_blast_radius_kinds() -> Vec<String> {
  vec![
    "READS".to_owned(),
    "WRITES".to_owned(),
    "CALLS".to_owned(),
    "IMPORTS".to_owned(),
    "EXTENDS".to_owned(),
    "IMPLEMENTS".to_owned(),
    "HANDLES".to_owned(),
    "RENDERS".to_owned(),
    "USES_HOOK".to_owned(),
    "RESOLVES".to_owned(),
    "PUBLISHES".to_owned(),
    "CONSUMES".to_owned(),
    "BINDS".to_owned(),
  ]
}

pub fn effective_blast_radius_edge_kinds(
  edge_kinds: Option<Vec<String>>,
) -> (Vec<String>, HashSet<String>) {
  effective_fixed_edge_kinds(edge_kinds, default_blast_radius_kinds)
}

pub fn default_route_to_data_kinds() -> Vec<String> {
  vec![
    "HANDLES".to_owned(),
    "RESOLVES".to_owned(),
    "CALLS".to_owned(),
    "READS".to_owned(),
    "WRITES".to_owned(),
    "PUBLISHES".to_owned(),
    "CONSUMES".to_owned(),
  ]
}

pub fn effective_route_to_data_edge_kinds(
  edge_kinds: Option<Vec<String>>,
) -> (Vec<String>, HashSet<String>) {
  effective_fixed_edge_kinds(edge_kinds, default_route_to_data_kinds)
}

fn effective_fixed_edge_kinds(
  edge_kinds: Option<Vec<String>>,
  defaults: fn() -> Vec<String>,
) -> (Vec<String>, HashSet<String>) {
  match edge_kinds {
    Some(list) if !list.is_empty() => {
      let set = list.iter().cloned().collect();
      (list, set)
    }
    _ => {
      let labels = defaults();
      let set = labels.iter().cloned().collect();
      (labels, set)
    }
  }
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

          line: None,
        },
        Node {
          id: "fn:demo::b".to_owned(),
          kind: "fn".to_owned(),
          name: Some("b".to_owned()),
          path: Some("src/lib.rs".to_owned()),

          line: None,
        },
        Node {
          id: "fn:demo::c".to_owned(),
          kind: "fn".to_owned(),
          name: Some("c".to_owned()),
          path: Some("src/lib.rs".to_owned()),

          line: None,
        },
        Node {
          id: "mod:demo".to_owned(),
          kind: "mod".to_owned(),
          name: Some("demo".to_owned()),
          path: Some("src/lib.rs".to_owned()),

          line: None,
        },
      ],
      vec![
        Edge::new("fn:demo::a", "fn:demo::b", "CALLS", 0.9),
        Edge::new("fn:demo::b", "fn:demo::c", "CALLS", 0.9),
        Edge::new("mod:demo", "fn:demo::a", "DEFINES", 1.0),
        Edge::new("mod:demo", "fn:demo::b", "IMPORTS", 0.95),
      ],
    )
  }

  #[test]
  fn depth_two_includes_chain_end() {
    let graph = chain_graph();
    let result = graph.neighbors("fn:demo::a", 2, None, 50).unwrap();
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
    let result = graph.neighbors("fn:demo::b", 1, Some(&kinds), 50).unwrap();
    assert!(result.edges.iter().all(|e| e.kind == "CALLS"));
    assert!(!result.edges.iter().any(|e| e.kind == "IMPORTS"));
  }

  #[test]
  fn node_limit_sets_partial() {
    let graph = chain_graph();
    let result = graph.neighbors("fn:demo::a", 2, None, 2).unwrap();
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

              line: None,
            },
            Node {
              id: "fn:demo::b".to_owned(),
              kind: "fn".to_owned(),
              name: Some("b".to_owned()),
              path: None,

              line: None,
            },
          ],
          edges: vec![Edge::new("fn:demo::a", "fn:demo::b", "CALLS", 0.9)],
        },
        "test",
      )
      .unwrap();

    let memory = MemoryGraph::from_store(&store).unwrap();
    let result = memory.neighbors("fn:demo::a", 1, None, 50).unwrap();
    assert_eq!(result.nodes.len(), 2);

    let _ = fs::remove_file(path);
  }

  fn impact_graph() -> MemoryGraph {
    MemoryGraph::from_parts(
      vec![
        node("column:public.users.user_id", "column", "user_id"),
        node("column:public.users.email", "column", "email"),
        node("fn:demo::save_user", "fn", "save_user"),
        node("route:POST /api/users", "route", "POST /api/users"),
        node(
          "component:src/RegisterForm.tsx#RegisterForm",
          "component",
          "RegisterForm",
        ),
        node("table:public.users", "table", "users"),
        node("mod:demo", "mod", "demo"),
      ],
      vec![
        Edge::new(
          "fn:demo::save_user",
          "column:public.users.user_id",
          "WRITES",
          0.85,
        ),
        Edge::new(
          "fn:demo::save_user",
          "column:public.users.email",
          "READS",
          0.8,
        ),
        Edge::new(
          "route:POST /api/users",
          "fn:demo::save_user",
          "HANDLES",
          0.9,
        ),
        Edge::new(
          "component:src/RegisterForm.tsx#RegisterForm",
          "route:POST /api/users",
          "CALLS",
          0.7,
        ),
        Edge::new(
          "table:public.users",
          "column:public.users.user_id",
          "CONTAINS",
          0.95,
        ),
        Edge::new("mod:demo", "fn:demo::save_user", "DEFINES", 1.0),
      ],
    )
  }

  fn node(id: &str, kind: &str, name: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(name.to_owned()),
      path: Some("src/lib.rs".to_owned()),
      line: None,
    }
  }

  #[test]
  fn blast_radius_follows_incoming_imports_not_outgoing() {
    let graph = MemoryGraph::from_parts(
      vec![
        node("mod:core", "mod", "core"),
        node("mod:api", "mod", "api"),
        node("mod:cli", "mod", "cli"),
      ],
      vec![
        Edge::new("mod:api", "mod:core", "IMPORTS", 0.9),
        Edge::new("mod:core", "mod:cli", "IMPORTS", 0.9),
      ],
    );
    let result = graph.blast_radius("mod:core", 2, None, 50).unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("mod:core"));
    assert!(ids.contains("mod:api"));
    assert!(!ids.contains("mod:cli"));
  }

  #[test]
  fn blast_radius_follows_incoming_handles() {
    let graph = impact_graph();
    let result = graph
      .blast_radius("column:public.users.user_id", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("column:public.users.user_id"));
    assert!(ids.contains("fn:demo::save_user"));
    assert!(ids.contains("route:POST /api/users"));
    assert_eq!(ids.len(), 3);
    assert!(!result.partial);
  }

  #[test]
  fn blast_radius_skips_outgoing_reads_and_schema_edges() {
    let graph = impact_graph();
    let result = graph
      .blast_radius("column:public.users.user_id", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(!ids.contains("column:public.users.email"));
    assert!(!ids.contains("table:public.users"));
    assert!(!ids.contains("mod:demo"));
  }

  #[test]
  fn blast_radius_node_limit_sets_partial() {
    let graph = impact_graph();
    let result = graph
      .blast_radius("column:public.users.user_id", 2, None, 2)
      .unwrap();
    assert!(result.partial);
    assert!(result.nodes.len() <= 2);
  }

  #[test]
  fn route_to_data_follows_outgoing_handles_and_writes() {
    let graph = impact_graph();
    let result = graph
      .route_to_data("route:POST /api/users", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("route:POST /api/users"));
    assert!(ids.contains("fn:demo::save_user"));
    assert!(ids.contains("column:public.users.user_id"));
    assert!(ids.contains("column:public.users.email"));
    assert!(!ids.contains("table:public.users"));
    assert!(!ids.contains("mod:demo"));
    assert!(!result.partial);
  }

  #[test]
  fn route_to_data_includes_incoming_calls_from_component() {
    let graph = impact_graph();
    let result = graph
      .route_to_data("route:POST /api/users", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("component:src/RegisterForm.tsx#RegisterForm"));
    assert!(ids.contains("fn:demo::save_user"));
    assert!(ids.contains("column:public.users.user_id"));
    assert!(result.edges.iter().any(|e| {
      e.src == "component:src/RegisterForm.tsx#RegisterForm"
        && e.dst == "route:POST /api/users"
        && e.kind == "CALLS"
    }));
    assert!(!ids.contains("table:public.users"));
    assert!(!ids.contains("mod:demo"));
    assert!(!result.partial);
  }
}
