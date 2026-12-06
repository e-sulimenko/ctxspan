use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{bail, Result};
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;
use petgraph::Direction;
use serde::Serialize;

use crate::graph::{Edge, Node};
use crate::store::GraphStore;
use crate::test_paths::is_test_source_path;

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

/// Which way a shortest path may travel: with the edges, against them, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PathDirection {
  Out,
  In,
  Both,
}

impl PathDirection {
  pub fn as_str(self) -> &'static str {
    match self {
      PathDirection::Out => "out",
      PathDirection::In => "in",
      PathDirection::Both => "both",
    }
  }
}

/// Outcome of `MemoryGraph::shortest_path`. Mapped to response strings in `query`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathStatus {
  Chain,
  Same,
  NotFound,
  Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathReason {
  MissingNode,
  NoPath,
  Budget,
  MaxHops,
}

/// One shortest chain from `from` to `to`, or why the search stopped.
pub(crate) struct PathHit {
  pub status: PathStatus,
  pub reason: Option<PathReason>,
  /// `from → … → to` order.
  pub nodes: Vec<Node>,
  /// `edges[i]` joins `nodes[i]` and `nodes[i + 1]`; src/dst keep the graph direction.
  pub edges: Vec<SubgraphEdge>,
  pub hops: usize,
  pub searched_nodes: usize,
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
    // A `route:` reaches its controller through `HANDLES`, a `gql:` operation
    // reaches its resolver through `RESOLVES`. Those hops identify the handler;
    // they are not data hops. Counting them would force callers to pass depth 4
    // just to see the handler read a collection through one service helper.
    let start = start_id.split_once(':').map(|(kind, _)| kind).unwrap_or("");
    let outgoing_depth = if matches!(start, "gql" | "gql_op" | "route") {
      depth.saturating_add(1)
    } else {
      depth
    };
    let outgoing = self.walk(
      start_id,
      outgoing_depth,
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
    let mut merged = merge_subgraphs(outgoing, incoming);
    suppress_test_handlers(start_id, &mut merged);
    Ok(merged)
  }

  fn walk(
    &self,
    start_id: &str,
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
    directions: &[Direction],
  ) -> Result<NeighborsSubgraph> {
    // Validate before the unknown-start shortcut: a bad depth is an error either way.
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

    let walk = self.walk_from(&[start_idx], depth, edge_kinds, node_limit, directions)?;
    Ok(self.subgraph_from_walk(walk, edge_kinds))
  }

  /// Incoming BFS from several starts with one shared visit budget. Distances are
  /// hops from the nearest start; the returned `hits` and `hops` let callers
  /// rebuild the path to a node. `blast_radius` is the single-start case.
  pub fn blast_radius_many(
    &self,
    seeds: &[String],
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
  ) -> Result<MultiWalk> {
    let default_kinds: HashSet<String> = default_blast_radius_kinds().into_iter().collect();
    let kinds = edge_kinds.unwrap_or(&default_kinds);
    let indices: Vec<NodeIndex> = seeds
      .iter()
      .filter_map(|id| self.index.get(id).copied())
      .collect();
    let walk = self.walk_from(
      &indices,
      depth,
      Some(kinds),
      node_limit,
      &[Direction::Incoming],
    )?;
    Ok(self.multi_walk(walk))
  }

  /// Outgoing BFS from one start ("what this code touches"). `edge_kinds` is
  /// required: callers pass an explicit effect plan, never "everything".
  pub fn effects(
    &self,
    start_id: &str,
    depth: usize,
    edge_kinds: &HashSet<String>,
    node_limit: usize,
  ) -> Result<MultiWalk> {
    // Validate before the unknown-start shortcut: a bad depth is an error either way.
    if depth > MAX_NEIGHBORS_DEPTH {
      bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
    }
    let Some(&start_idx) = self.index.get(start_id) else {
      return Ok(MultiWalk::empty());
    };
    let walk = self.walk_from(
      &[start_idx],
      depth,
      Some(edge_kinds),
      node_limit,
      &[Direction::Outgoing],
    )?;
    Ok(self.multi_walk(walk))
  }

  /// Deterministic BFS with predecessors between two stored nodes.
  ///
  /// Neighbors are sorted by `(kind, other_id)` so two equal-length chains always
  /// resolve the same way. `direction` decides which edges may be followed;
  /// returned edges keep the real graph direction. `From`/`to` must exist: a
  /// caller that resolves names first maps `MissingNode` itself.
  pub(crate) fn shortest_path(
    &self,
    from_id: &str,
    to_id: &str,
    edge_kinds: &HashSet<String>,
    direction: PathDirection,
    max_hops: usize,
    node_limit: usize,
  ) -> PathHit {
    let missing = |reason: PathReason| PathHit {
      status: PathStatus::NotFound,
      reason: Some(reason),
      nodes: Vec::new(),
      edges: Vec::new(),
      hops: 0,
      searched_nodes: 0,
    };
    let Some(&start) = self.index.get(from_id) else {
      return missing(PathReason::MissingNode);
    };
    let Some(&goal) = self.index.get(to_id) else {
      return missing(PathReason::MissingNode);
    };
    let node_for = |idx: NodeIndex| {
      self
        .graph
        .node_weight(idx)
        .and_then(|id| self.nodes.get(id))
        .cloned()
    };
    if start == goal {
      return PathHit {
        status: PathStatus::Same,
        reason: None,
        nodes: node_for(start).into_iter().collect(),
        edges: Vec::new(),
        hops: 0,
        searched_nodes: 1,
      };
    }

    let dirs: &[Direction] = match direction {
      PathDirection::Out => &[Direction::Outgoing],
      PathDirection::In => &[Direction::Incoming],
      PathDirection::Both => &[Direction::Outgoing, Direction::Incoming],
    };

    let mut seen: HashSet<NodeIndex> = HashSet::new();
    seen.insert(start);
    let mut depth: HashMap<NodeIndex, usize> = HashMap::new();
    depth.insert(start, 0);
    let mut parent: HashMap<NodeIndex, (NodeIndex, SubgraphEdge)> = HashMap::new();
    let mut queue: VecDeque<NodeIndex> = VecDeque::new();
    queue.push_back(start);
    let mut max_depth_hit = false;
    let mut found: Option<NodeIndex> = None;

    while let Some(current) = queue.pop_front() {
      let hop = depth[&current];
      if hop == max_hops {
        max_depth_hit = true;
        continue;
      }
      for (other_idx, edge) in self.path_neighbors(current, dirs, edge_kinds) {
        if seen.contains(&other_idx) {
          continue;
        }
        if seen.len() >= node_limit {
          return PathHit {
            status: PathStatus::Limit,
            reason: Some(PathReason::Budget),
            nodes: Vec::new(),
            edges: Vec::new(),
            hops: 0,
            searched_nodes: seen.len(),
          };
        }
        seen.insert(other_idx);
        depth.insert(other_idx, hop + 1);
        parent.insert(other_idx, (current, edge));
        queue.push_back(other_idx);
        if other_idx == goal {
          found = Some(other_idx);
          break;
        }
      }
      if found.is_some() {
        break;
      }
    }

    let Some(goal_idx) = found else {
      return PathHit {
        status: if max_depth_hit {
          PathStatus::Limit
        } else {
          PathStatus::NotFound
        },
        reason: Some(if max_depth_hit {
          PathReason::MaxHops
        } else {
          PathReason::NoPath
        }),
        nodes: Vec::new(),
        edges: Vec::new(),
        hops: 0,
        searched_nodes: seen.len(),
      };
    };

    let mut chain_idx = vec![goal_idx];
    let mut chain_edges = Vec::new();
    let mut cursor = goal_idx;
    while let Some((prev, edge)) = parent.get(&cursor) {
      chain_edges.push(edge.clone());
      chain_idx.push(*prev);
      cursor = *prev;
    }
    chain_idx.reverse();
    chain_edges.reverse();
    let nodes = chain_idx.iter().filter_map(|idx| node_for(*idx)).collect();
    PathHit {
      status: PathStatus::Chain,
      reason: None,
      nodes,
      edges: chain_edges,
      hops: chain_idx.len().saturating_sub(1),
      searched_nodes: seen.len(),
    }
  }

  /// Sorted, kind-filtered neighbors of one node for `shortest_path`.
  fn path_neighbors(
    &self,
    current: NodeIndex,
    dirs: &[Direction],
    edge_kinds: &HashSet<String>,
  ) -> Vec<(NodeIndex, SubgraphEdge)> {
    let mut nexts: Vec<(String, String, NodeIndex, SubgraphEdge)> = Vec::new();
    for dir in dirs {
      for edge_idx in self.graph.edges_directed(current, *dir) {
        let weight = edge_idx.weight();
        if !edge_kinds.contains(&weight.kind) {
          continue;
        }
        let (src_idx, dst_idx) = (edge_idx.source(), edge_idx.target());
        let other_idx = if src_idx == current { dst_idx } else { src_idx };
        let other_id = self.graph[other_idx].clone();
        nexts.push((
          weight.kind.clone(),
          other_id,
          other_idx,
          SubgraphEdge {
            src: self.graph[src_idx].clone(),
            dst: self.graph[dst_idx].clone(),
            kind: weight.kind.clone(),
            confidence: weight.confidence,
            source_extractor: weight.source_extractor.clone(),
            source_path: weight.source_path.clone(),
            source_line: weight.source_line,
          },
        ));
      }
    }
    nexts.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let mut seen_next: HashSet<NodeIndex> = HashSet::new();
    nexts
      .into_iter()
      .filter(|(_, _, idx, _)| seen_next.insert(*idx))
      .map(|(_, _, idx, edge)| (idx, edge))
      .collect()
  }

  pub fn node(&self, id: &str) -> Option<&Node> {
    self.nodes.get(id)
  }

  fn walk_from(
    &self,
    seeds: &[NodeIndex],
    depth: usize,
    edge_kinds: Option<&HashSet<String>>,
    node_limit: usize,
    directions: &[Direction],
  ) -> Result<WalkOutput> {
    if depth > MAX_NEIGHBORS_DEPTH {
      bail!("depth {depth} exceeds maximum {MAX_NEIGHBORS_DEPTH}");
    }

    let mut visited: HashMap<NodeIndex, usize> = HashMap::new();
    let mut hops: HashMap<NodeIndex, WalkHopInternal> = HashMap::new();
    let mut queue = VecDeque::new();
    for &seed in seeds {
      if visited.contains_key(&seed) {
        continue;
      }
      visited.insert(seed, 0);
      hops.insert(
        seed,
        WalkHopInternal {
          parent: None,
          edge_kind: None,
          confidence: None,
        },
      );
      queue.push_back((seed, 0));
    }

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
          hops.insert(
            neighbor_idx,
            WalkHopInternal {
              parent: Some(current),
              edge_kind: Some(weight.kind.clone()),
              confidence: Some(weight.confidence),
            },
          );
          if next_hop < depth {
            queue.push_back((neighbor_idx, next_hop));
          }
        }
      }
    }

    if visited.len() > node_limit {
      partial = true;
    }

    Ok(WalkOutput {
      visited,
      hops,
      partial,
      omitted: omitted_ids.len(),
    })
  }

  fn subgraph_from_walk(
    &self,
    walk: WalkOutput,
    edge_kinds: Option<&HashSet<String>>,
  ) -> NeighborsSubgraph {
    let included: HashSet<NodeIndex> = walk.visited.keys().copied().collect();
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

    NeighborsSubgraph {
      nodes,
      edges,
      partial: walk.partial,
      omitted: walk.omitted,
    }
  }

  fn multi_walk(&self, walk: WalkOutput) -> MultiWalk {
    let mut hits: Vec<WalkHit> = walk
      .visited
      .iter()
      .map(|(idx, distance)| WalkHit {
        id: self.graph[*idx].clone(),
        distance: *distance,
      })
      .collect();
    hits.sort_by(|a, b| a.distance.cmp(&b.distance).then_with(|| a.id.cmp(&b.id)));

    let hops = walk
      .hops
      .into_iter()
      .map(|(idx, hop)| {
        (
          self.graph[idx].clone(),
          WalkHop {
            parent: hop.parent.map(|parent| self.graph[parent].clone()),
            edge_kind: hop.edge_kind,
            confidence: hop.confidence,
          },
        )
      })
      .collect();

    MultiWalk {
      hits,
      hops,
      partial: walk.partial,
      omitted: walk.omitted,
    }
  }
}

struct WalkOutput {
  visited: HashMap<NodeIndex, usize>,
  hops: HashMap<NodeIndex, WalkHopInternal>,
  partial: bool,
  omitted: usize,
}

struct WalkHopInternal {
  parent: Option<NodeIndex>,
  edge_kind: Option<String>,
  confidence: Option<f32>,
}

/// One node reached by a multi-start walk and its hop distance from the nearest start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkHit {
  pub id: String,
  pub distance: usize,
}

/// Where a reached node came from. `parent` is `None` for a start node.
#[derive(Debug, Clone, PartialEq)]
pub struct WalkHop {
  pub parent: Option<String>,
  pub edge_kind: Option<String>,
  pub confidence: Option<f32>,
}

/// Multi-start walk result: distance-sorted hits, parent links for `via`
/// reconstruction, and the same `partial`/`omitted` contract as `NeighborsSubgraph`.
#[derive(Debug, Clone, PartialEq)]
pub struct MultiWalk {
  pub hits: Vec<WalkHit>,
  pub hops: HashMap<String, WalkHop>,
  pub partial: bool,
  pub omitted: usize,
}

impl MultiWalk {
  pub fn empty() -> Self {
    Self {
      hits: Vec::new(),
      hops: HashMap::new(),
      partial: false,
      omitted: 0,
    }
  }
}

#[path = "cycles.rs"]
mod cycles;

/// A route id can be defined by a spec helper and by the production router.
/// `route_to_data` should show the production handler, not the test double.
fn suppress_test_handlers(start_id: &str, subgraph: &mut NeighborsSubgraph) {
  let has_production = subgraph.edges.iter().any(|e| {
    e.kind == "HANDLES" && e.src == start_id && !is_test_source_path(e.source_path.as_deref())
  });
  if !has_production {
    return;
  }
  subgraph.edges.retain(|e| {
    !(e.kind == "HANDLES" && e.src == start_id && is_test_source_path(e.source_path.as_deref()))
  });
  let mut used: HashSet<&str> = HashSet::new();
  used.insert(start_id);
  for edge in &subgraph.edges {
    used.insert(edge.src.as_str());
    used.insert(edge.dst.as_str());
  }
  subgraph
    .nodes
    .retain(|node| used.contains(node.id.as_str()));
}

pub(crate) fn merge_subgraphs(a: NeighborsSubgraph, b: NeighborsSubgraph) -> NeighborsSubgraph {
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
    // `gql_op` (a document name) points at the shared contract node.
    "ALIASES".to_owned(),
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

/// Every stored edge kind except `DEFINES`, in a stable order.
pub fn default_path_kinds() -> Vec<String> {
  vec![
    "CALLS".to_owned(),
    "IMPORTS".to_owned(),
    "REFERENCES".to_owned(),
    "EXTENDS".to_owned(),
    "IMPLEMENTS".to_owned(),
    "HANDLES".to_owned(),
    "RESOLVES".to_owned(),
    "READS".to_owned(),
    "WRITES".to_owned(),
    "PUBLISHES".to_owned(),
    "CONSUMES".to_owned(),
    "RENDERS".to_owned(),
    "USES_HOOK".to_owned(),
    "BINDS".to_owned(),
  ]
}

pub fn effective_path_kinds(edge_kinds: Option<Vec<String>>) -> (Vec<String>, HashSet<String>) {
  effective_fixed_edge_kinds(edge_kinds, default_path_kinds)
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

  /// Boundary between `blast_radius` and `impact`: a `fn` seed reaches its route
  /// (incoming HANDLES) but never its own READS/WRITES targets.
  #[test]
  fn unknown_start_still_validates_depth() {
    let graph = chain_graph();
    let error = graph
      .neighbors("fn:demo::missing", 6, None, 50)
      .unwrap_err();
    assert!(error.to_string().contains("exceeds maximum 5"));
    assert!(graph
      .neighbors("fn:demo::missing", 2, None, 50)
      .unwrap()
      .nodes
      .is_empty());
  }

  #[test]
  fn blast_radius_does_not_follow_outgoing_effects() {
    let graph = impact_graph();
    let result = graph
      .blast_radius("fn:demo::save_user", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("route:POST /api/users"));
    assert!(!ids.contains("column:public.users.user_id"));
    assert!(!ids.contains("column:public.users.email"));
  }

  #[test]
  fn blast_radius_many_keeps_hops_and_min_distance() {
    let graph = impact_graph();
    let kinds: HashSet<String> = default_blast_radius_kinds().into_iter().collect();
    let walk = graph
      .blast_radius_many(
        &[
          "fn:demo::save_user".to_owned(),
          "column:public.users.user_id".to_owned(),
        ],
        2,
        Some(&kinds),
        50,
      )
      .unwrap();
    let distance = |id: &str| walk.hits.iter().find(|h| h.id == id).map(|h| h.distance);
    assert_eq!(distance("fn:demo::save_user"), Some(0));
    assert_eq!(distance("column:public.users.user_id"), Some(0));
    assert_eq!(distance("route:POST /api/users"), Some(1));
    let hop = walk.hops.get("route:POST /api/users").unwrap();
    assert_eq!(hop.parent.as_deref(), Some("fn:demo::save_user"));
    assert_eq!(hop.edge_kind.as_deref(), Some("HANDLES"));
    assert_eq!(hop.confidence, Some(0.9));
    assert_eq!(walk.hops.get("fn:demo::save_user").unwrap().parent, None);
  }

  #[test]
  fn effects_walks_outgoing_only() {
    let graph = impact_graph();
    let kinds: HashSet<String> = ["READS".to_owned(), "WRITES".to_owned()]
      .into_iter()
      .collect();
    let walk = graph.effects("fn:demo::save_user", 1, &kinds, 50).unwrap();
    let ids: Vec<&str> = walk.hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(
      ids,
      vec![
        "fn:demo::save_user",
        "column:public.users.email",
        "column:public.users.user_id"
      ]
    );
    assert!(!ids.contains(&"route:POST /api/users"));
  }

  #[test]
  fn effects_unknown_start_still_validates_depth() {
    let graph = impact_graph();
    let kinds: HashSet<String> = ["READS".to_owned(), "WRITES".to_owned()]
      .into_iter()
      .collect();
    let error = graph
      .effects("fn:demo::missing", 6, &kinds, 50)
      .unwrap_err();
    assert!(error.to_string().contains("exceeds maximum 5"));
    assert!(graph
      .effects("fn:demo::missing", 2, &kinds, 50)
      .unwrap()
      .hits
      .is_empty());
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

  #[test]
  fn route_to_data_prefers_production_handler_over_spec() {
    let graph = MemoryGraph::from_parts(
      vec![
        node(
          "route:GET /glossary-terms/download",
          "route",
          "GET /glossary-terms/download",
        ),
        node(
          "fn:src/routes/glossaryTerm/index.ts#download",
          "fn",
          "download",
        ),
        node(
          "fn:src/routes/permissionsCoverage.spec.js#handler",
          "fn",
          "handler",
        ),
      ],
      vec![
        Edge::new(
          "route:GET /glossary-terms/download",
          "fn:src/routes/glossaryTerm/index.ts#download",
          "HANDLES",
          0.9,
        )
        .observed("src/routes/glossaryTerm/index.ts", 7),
        Edge::new(
          "route:GET /glossary-terms/download",
          "fn:src/routes/permissionsCoverage.spec.js#handler",
          "HANDLES",
          0.9,
        )
        .observed("src/routes/permissionsCoverage.spec.js", 27),
      ],
    );
    let result = graph
      .route_to_data("route:GET /glossary-terms/download", 2, None, 50)
      .unwrap();
    let ids: HashSet<_> = result.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("fn:src/routes/glossaryTerm/index.ts#download"));
    assert!(!ids.contains("fn:src/routes/permissionsCoverage.spec.js#handler"));
    assert!(!result.edges.iter().any(|e| {
      e.kind == "HANDLES" && e.dst == "fn:src/routes/permissionsCoverage.spec.js#handler"
    }));
  }
  fn path_kinds() -> HashSet<String> {
    default_path_kinds().into_iter().collect()
  }

  fn split_graph() -> MemoryGraph {
    MemoryGraph::from_parts(
      vec![
        node("fn:p::a", "fn", "a"),
        node("fn:p::b", "fn", "b"),
        node("fn:p::c", "fn", "c"),
      ],
      vec![Edge::new("fn:p::a", "fn:p::b", "CALLS", 0.9)],
    )
  }

  #[test]
  fn shortest_path_direct_and_stepped() {
    let graph = chain_graph();
    let kinds = path_kinds();
    let direct = graph.shortest_path(
      "fn:demo::a",
      "fn:demo::b",
      &kinds,
      PathDirection::Out,
      8,
      50,
    );
    assert_eq!(direct.status, PathStatus::Chain);
    assert_eq!(direct.hops, 1);
    assert_eq!(direct.edges[0].kind, "CALLS");
    assert_eq!(direct.edges[0].src, "fn:demo::a");
    assert_eq!(direct.edges[0].dst, "fn:demo::b");

    let stepped = graph.shortest_path(
      "fn:demo::a",
      "fn:demo::c",
      &kinds,
      PathDirection::Out,
      8,
      50,
    );
    assert_eq!(stepped.status, PathStatus::Chain);
    assert_eq!(stepped.hops, 2);
    let ids: Vec<&str> = stepped.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["fn:demo::a", "fn:demo::b", "fn:demo::c"]);
    let edge_kinds: Vec<&str> = stepped.edges.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(edge_kinds, ["CALLS", "CALLS"]);
  }

  #[test]
  fn shortest_path_same_missing_no_path() {
    let graph = split_graph();
    let kinds = path_kinds();
    let same = graph.shortest_path("fn:p::a", "fn:p::a", &kinds, PathDirection::Out, 8, 50);
    assert_eq!(same.status, PathStatus::Same);
    assert_eq!(same.hops, 0);
    assert_eq!(same.nodes.len(), 1);

    let missing = graph.shortest_path("fn:p::nope", "fn:p::a", &kinds, PathDirection::Out, 8, 50);
    assert_eq!(missing.status, PathStatus::NotFound);
    assert_eq!(missing.reason, Some(PathReason::MissingNode));

    let no_path = graph.shortest_path("fn:p::a", "fn:p::c", &kinds, PathDirection::Out, 8, 50);
    assert_eq!(no_path.status, PathStatus::NotFound);
    assert_eq!(no_path.reason, Some(PathReason::NoPath));
    assert!(no_path.nodes.is_empty());
  }

  #[test]
  fn shortest_path_respects_kinds() {
    let graph = chain_graph();
    let calls: HashSet<String> = ["CALLS".to_owned()].into_iter().collect();
    let imports: HashSet<String> = ["IMPORTS".to_owned()].into_iter().collect();
    assert_eq!(
      graph
        .shortest_path(
          "fn:demo::a",
          "fn:demo::b",
          &imports,
          PathDirection::Out,
          8,
          50
        )
        .status,
      PathStatus::NotFound
    );
    assert_eq!(
      graph
        .shortest_path(
          "fn:demo::a",
          "fn:demo::b",
          &calls,
          PathDirection::Out,
          8,
          50
        )
        .status,
      PathStatus::Chain
    );
    // `DEFINES` is not part of the default path kinds.
    let defaults = path_kinds();
    assert!(!defaults.contains("DEFINES"));
    let via_defines = graph.shortest_path(
      "mod:demo",
      "fn:demo::a",
      &defaults,
      PathDirection::Out,
      8,
      50,
    );
    assert_eq!(via_defines.status, PathStatus::NotFound);
  }

  #[test]
  fn shortest_path_direction_in_and_both() {
    let graph = split_graph();
    let kinds = path_kinds();
    let forward = graph.shortest_path("fn:p::b", "fn:p::a", &kinds, PathDirection::Out, 8, 50);
    assert_eq!(forward.status, PathStatus::NotFound);

    let backward = graph.shortest_path("fn:p::b", "fn:p::a", &kinds, PathDirection::In, 8, 50);
    assert_eq!(backward.status, PathStatus::Chain);
    assert_eq!(backward.hops, 1);
    assert_eq!(backward.edges[0].src, "fn:p::a");
    assert_eq!(backward.edges[0].dst, "fn:p::b");

    let both = graph.shortest_path("fn:p::b", "fn:p::a", &kinds, PathDirection::Both, 8, 50);
    assert_eq!(both.status, PathStatus::Chain);
    assert_eq!(both.edges[0].src, "fn:p::a");
    assert_eq!(both.edges[0].dst, "fn:p::b");
  }

  #[test]
  fn shortest_path_is_deterministic() {
    let graph = MemoryGraph::from_parts(
      vec![
        node("fn:d::a", "fn", "a"),
        node("fn:d::b", "fn", "b"),
        node("fn:d::c", "fn", "c"),
        node("fn:d::d", "fn", "d"),
      ],
      vec![
        Edge::new("fn:d::a", "fn:d::b", "CALLS", 0.9),
        Edge::new("fn:d::a", "fn:d::c", "CALLS", 0.9),
        Edge::new("fn:d::b", "fn:d::d", "CALLS", 0.9),
        Edge::new("fn:d::c", "fn:d::d", "CALLS", 0.9),
      ],
    );
    let kinds = path_kinds();
    for _ in 0..5 {
      let hit = graph.shortest_path("fn:d::a", "fn:d::d", &kinds, PathDirection::Out, 8, 50);
      let ids: Vec<&str> = hit.nodes.iter().map(|n| n.id.as_str()).collect();
      assert_eq!(ids, ["fn:d::a", "fn:d::b", "fn:d::d"]);
    }
  }

  #[test]
  fn shortest_path_reports_budget() {
    let graph = chain_graph();
    let kinds = path_kinds();
    let hit = graph.shortest_path("fn:demo::a", "fn:demo::c", &kinds, PathDirection::Out, 8, 2);
    assert_eq!(hit.status, PathStatus::Limit);
    assert_eq!(hit.reason, Some(PathReason::Budget));
    assert_eq!(hit.searched_nodes, 2);
    assert!(hit.nodes.is_empty());
  }
}
