use std::collections::{HashMap, HashSet, VecDeque};

use petgraph::algo::tarjan_scc;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;

use super::{CycleHit, CycleHits, EdgeWeight, HubHit, MemoryGraph, ModuleGraph, SubgraphEdge};
use crate::graph::Node;

const MODULE_KINDS: &[&str] = &["mod", "pkg", "crate", "file"];
const SOURCE_EXTENSIONS: &[&str] = &[".tsx", ".ts", ".jsx", ".js", ".rs"];

const HUB_LIMIT: usize = 20;

impl MemoryGraph {
  pub(crate) fn cycles(&self, kind: &str, limit: usize) -> CycleHits {
    let cycles = match kind {
      "CALLS" => call_components(self),
      "IMPORTS" => import_components(self),
      _ => Vec::new(),
    };
    finish(cycles, limit)
  }

  /// Incoming and outgoing degree of `CALLS` edges whose both ends are `fn`.
  pub(crate) fn hubs(&self) -> (Vec<HubHit>, Vec<HubHit>) {
    let mut incoming: HashMap<String, usize> = HashMap::new();
    let mut outgoing: HashMap<String, usize> = HashMap::new();

    for edge_idx in self.graph.edge_indices() {
      let weight = &self.graph[edge_idx];
      if weight.kind != "CALLS" {
        continue;
      }
      let (src_idx, dst_idx) = self.graph.edge_endpoints(edge_idx).unwrap();
      let src_id = &self.graph[src_idx];
      let dst_id = &self.graph[dst_idx];
      let Some(src_node) = self.nodes.get(src_id) else {
        continue;
      };
      let Some(dst_node) = self.nodes.get(dst_id) else {
        continue;
      };
      if src_node.kind != "fn" || dst_node.kind != "fn" {
        continue;
      }
      *outgoing.entry(src_id.clone()).or_default() += 1;
      *incoming.entry(dst_id.clone()).or_default() += 1;
    }

    (rank_hubs(self, incoming), rank_hubs(self, outgoing))
  }

  /// Modules with the most IMPORTS links, and the edges between those modules.
  pub(crate) fn module_imports(&self, limit: usize) -> ModuleGraph {
    let confidence = collapsed_import_edges(self);
    let mut degree: HashMap<String, usize> = HashMap::new();
    for (src, dst) in confidence.keys() {
      *degree.entry(src.clone()).or_default() += 1;
      *degree.entry(dst.clone()).or_default() += 1;
    }
    let mut ranked: Vec<(String, usize)> = degree.into_iter().filter(|(_, n)| *n > 0).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let omitted_by_limit = ranked.len().saturating_sub(limit);
    ranked.truncate(limit);
    let keep: HashSet<String> = ranked.iter().map(|(id, _)| id.clone()).collect();
    let mut nodes: Vec<Node> = keep.iter().map(|id| node_for_collapsed(self, id)).collect();
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    let mut edges: Vec<SubgraphEdge> = confidence
      .into_iter()
      .filter(|((src, dst), _)| keep.contains(src) && keep.contains(dst))
      .map(|((src, dst), confidence)| SubgraphEdge {
        src,
        dst,
        kind: "IMPORTS".to_owned(),
        confidence,
        source_extractor: None,
        source_path: None,
        source_line: None,
      })
      .collect();
    edges.sort_by(|a, b| (&a.src, &a.dst).cmp(&(&b.src, &b.dst)));
    ModuleGraph {
      nodes,
      edges,
      omitted_by_limit,
    }
  }

  /// Shortest chain of collapsed IMPORTS modules from `from_id` to `to_id`.
  pub(crate) fn module_import_path(&self, from_id: &str, to_id: &str) -> ImportPath {
    let start = collapse_import_id(from_id, &kind_of(self, from_id));
    let goal = collapse_import_id(to_id, &kind_of(self, to_id));
    if start == goal {
      return ImportPath {
        status: "same",
        nodes: vec![node_for_collapsed(self, &start)],
        edges: Vec::new(),
      };
    }
    let adj = collapsed_import_hops(self);
    let mut parent: HashMap<String, (String, ImportHop)> = HashMap::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    seen.insert(start.clone());
    queue.push_back(start.clone());
    while let Some(current) = queue.pop_front() {
      if current == goal {
        break;
      }
      let Some(hops) = adj.get(&current) else {
        continue;
      };
      for hop in hops {
        if !seen.insert(hop.dst.clone()) {
          continue;
        }
        parent.insert(hop.dst.clone(), (current.clone(), hop.clone()));
        queue.push_back(hop.dst.clone());
      }
    }
    if !parent.contains_key(&goal) {
      return ImportPath {
        status: "none",
        nodes: vec![
          node_for_collapsed(self, &start),
          node_for_collapsed(self, &goal),
        ],
        edges: Vec::new(),
      };
    }
    let mut chain = vec![goal.clone()];
    let mut cursor = goal.clone();
    while cursor != start {
      let (prev, _) = parent.get(&cursor).unwrap();
      cursor = prev.clone();
      chain.push(cursor.clone());
    }
    chain.reverse();
    let mut edges = Vec::new();
    for pair in chain.windows(2) {
      let (_, hop) = parent.get(&pair[1]).unwrap();
      edges.push(SubgraphEdge {
        src: pair[0].clone(),
        dst: pair[1].clone(),
        kind: "IMPORTS".to_owned(),
        confidence: hop.confidence,
        source_extractor: hop.source_extractor.clone(),
        source_path: hop.source_path.clone(),
        source_line: hop.source_line,
      });
    }
    ImportPath {
      status: "chain",
      nodes: chain
        .iter()
        .map(|id| node_for_collapsed(self, id))
        .collect(),
      edges,
    }
  }
}

pub(crate) struct ImportPath {
  pub status: &'static str,
  pub nodes: Vec<Node>,
  pub edges: Vec<SubgraphEdge>,
}

#[derive(Clone)]
struct ImportHop {
  dst: String,
  confidence: f32,
  source_extractor: Option<String>,
  source_path: Option<String>,
  source_line: Option<u32>,
}

fn kind_of(graph: &MemoryGraph, id: &str) -> String {
  if let Some(node) = graph.nodes.get(id) {
    return node.kind.clone();
  }
  id.split_once(':')
    .map(|(kind, _)| kind.to_owned())
    .unwrap_or_default()
}

fn collapsed_import_hops(graph: &MemoryGraph) -> HashMap<String, Vec<ImportHop>> {
  let mut hops: HashMap<String, Vec<ImportHop>> = HashMap::new();
  for edge_idx in graph.graph.edge_indices() {
    let weight = &graph.graph[edge_idx];
    if weight.kind != "IMPORTS" {
      continue;
    }
    let (src_idx, dst_idx) = graph.graph.edge_endpoints(edge_idx).unwrap();
    let Some(src_node) = graph.nodes.get(&graph.graph[src_idx]) else {
      continue;
    };
    let Some(dst_node) = graph.nodes.get(&graph.graph[dst_idx]) else {
      continue;
    };
    let src = collapse_import_id(&src_node.id, &src_node.kind);
    let dst = collapse_import_id(&dst_node.id, &dst_node.kind);
    if src == dst {
      continue;
    }
    let list = hops.entry(src).or_default();
    if let Some(existing) = list.iter_mut().find(|hop| hop.dst == dst) {
      if existing.source_path.is_none() && weight.source_path.is_some() {
        existing.confidence = weight.confidence;
        existing.source_extractor = weight.source_extractor.clone();
        existing.source_path = weight.source_path.clone();
        existing.source_line = weight.source_line;
      }
      continue;
    }
    list.push(ImportHop {
      dst,
      confidence: weight.confidence,
      source_extractor: weight.source_extractor.clone(),
      source_path: weight.source_path.clone(),
      source_line: weight.source_line,
    });
  }
  hops
}

fn call_components(graph: &MemoryGraph) -> Vec<CycleHit> {
  let mut filtered: DiGraph<String, EdgeWeight> = DiGraph::new();
  let mut index: HashMap<String, NodeIndex> = HashMap::new();

  for edge_idx in graph.graph.edge_indices() {
    let weight = &graph.graph[edge_idx];
    if weight.kind != "CALLS" {
      continue;
    }
    let (src_idx, dst_idx) = graph.graph.edge_endpoints(edge_idx).unwrap();
    let src_id = &graph.graph[src_idx];
    let dst_id = &graph.graph[dst_idx];
    let Some(src_node) = graph.nodes.get(src_id) else {
      continue;
    };
    let Some(dst_node) = graph.nodes.get(dst_id) else {
      continue;
    };
    if src_node.kind != "fn" || dst_node.kind != "fn" {
      continue;
    }
    let src = ensure_node(&mut filtered, &mut index, src_id);
    let dst = ensure_node(&mut filtered, &mut index, dst_id);
    filtered.add_edge(src, dst, weight.clone());
  }

  let mut hits = Vec::new();
  for component in tarjan_scc(&filtered) {
    if component.is_empty() {
      continue;
    }
    let recursive = component.len() == 1 && has_self_edge(&filtered, component[0]);
    if component.len() == 1 && !recursive {
      continue;
    }
    let member: HashSet<NodeIndex> = component.iter().copied().collect();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for idx in &component {
      if let Some(node) = graph.nodes.get(&filtered[*idx]) {
        nodes.push(node.clone());
      }
    }
    for edge in filtered.edge_references() {
      if !member.contains(&edge.source()) || !member.contains(&edge.target()) {
        continue;
      }
      let weight = edge.weight();
      edges.push(SubgraphEdge {
        src: filtered[edge.source()].clone(),
        dst: filtered[edge.target()].clone(),
        kind: weight.kind.clone(),
        confidence: weight.confidence,
        source_extractor: weight.source_extractor.clone(),
        source_path: weight.source_path.clone(),
        source_line: weight.source_line,
      });
    }
    hits.push(CycleHit {
      nodes,
      edges,
      recursive,
    });
  }
  hits
}

fn collapsed_import_edges(graph: &MemoryGraph) -> HashMap<(String, String), f32> {
  let mut confidence: HashMap<(String, String), f32> = HashMap::new();
  for edge_idx in graph.graph.edge_indices() {
    let weight = &graph.graph[edge_idx];
    if weight.kind != "IMPORTS" {
      continue;
    }
    let (src_idx, dst_idx) = graph.graph.edge_endpoints(edge_idx).unwrap();
    let src_id = &graph.graph[src_idx];
    let dst_id = &graph.graph[dst_idx];
    let Some(src_node) = graph.nodes.get(src_id) else {
      continue;
    };
    let Some(dst_node) = graph.nodes.get(dst_id) else {
      continue;
    };
    let src = collapse_import_id(&src_node.id, &src_node.kind);
    let dst = collapse_import_id(&dst_node.id, &dst_node.kind);
    if src == dst {
      continue;
    }
    confidence
      .entry((src, dst))
      .and_modify(|current| *current = current.min(weight.confidence))
      .or_insert(weight.confidence);
  }
  confidence
}

fn import_components(graph: &MemoryGraph) -> Vec<CycleHit> {
  let confidence = collapsed_import_edges(graph);

  let mut filtered: DiGraph<String, f32> = DiGraph::new();
  let mut index: HashMap<String, NodeIndex> = HashMap::new();
  for ((src, dst), conf) in &confidence {
    let src_idx = ensure_node(&mut filtered, &mut index, src);
    let dst_idx = ensure_node(&mut filtered, &mut index, dst);
    filtered.add_edge(src_idx, dst_idx, *conf);
  }

  let mut hits = Vec::new();
  for component in tarjan_scc(&filtered) {
    if component.len() < 2 {
      continue;
    }
    let member: HashSet<NodeIndex> = component.iter().copied().collect();
    let mut nodes = Vec::with_capacity(component.len());
    for idx in &component {
      nodes.push(node_for_collapsed(graph, &filtered[*idx]));
    }
    let mut edges = Vec::new();
    for edge in filtered.edge_references() {
      if !member.contains(&edge.source()) || !member.contains(&edge.target()) {
        continue;
      }
      edges.push(SubgraphEdge {
        src: filtered[edge.source()].clone(),
        dst: filtered[edge.target()].clone(),
        kind: "IMPORTS".to_owned(),
        confidence: *edge.weight(),
        source_extractor: None,
        source_path: None,
        source_line: None,
      });
    }
    hits.push(CycleHit {
      nodes,
      edges,
      recursive: false,
    });
  }
  hits
}

fn collapse_import_id(id: &str, kind: &str) -> String {
  if MODULE_KINDS.contains(&kind) {
    return id.to_owned();
  }
  let Some((_, rest)) = id.split_once(':') else {
    return id.to_owned();
  };
  if let Some((module, _)) = rest.rsplit_once("::") {
    return format!("mod:{module}");
  }
  if let Some((path, _)) = rest.split_once('#') {
    return format!("mod:{}", strip_source_extension(path));
  }
  id.to_owned()
}

fn strip_source_extension(path: &str) -> &str {
  for ext in SOURCE_EXTENSIONS {
    if let Some(stripped) = path.strip_suffix(ext) {
      return stripped;
    }
  }
  path
}

fn node_for_collapsed(graph: &MemoryGraph, id: &str) -> Node {
  if let Some(node) = graph.nodes.get(id) {
    return node.clone();
  }
  let kind = id.split_once(':').map(|(kind, _)| kind).unwrap_or(id);
  Node {
    id: id.to_owned(),
    kind: kind.to_owned(),
    name: None,
    path: None,
    line: None,
  }
}

fn ensure_node<E>(
  graph: &mut DiGraph<String, E>,
  index: &mut HashMap<String, NodeIndex>,
  id: &str,
) -> NodeIndex {
  if let Some(&idx) = index.get(id) {
    return idx;
  }
  let idx = graph.add_node(id.to_owned());
  index.insert(id.to_owned(), idx);
  idx
}

fn has_self_edge<E>(graph: &DiGraph<String, E>, node: NodeIndex) -> bool {
  graph.edges(node).any(|edge| edge.target() == node)
}

fn rank_hubs(graph: &MemoryGraph, degrees: HashMap<String, usize>) -> Vec<HubHit> {
  let mut hits: Vec<HubHit> = degrees
    .into_iter()
    .filter(|(_, degree)| *degree > 0)
    .filter_map(|(id, degree)| {
      let node = graph.nodes.get(&id)?.clone();
      Some(HubHit { node, degree })
    })
    .collect();
  hits.sort_by(|a, b| {
    b.degree
      .cmp(&a.degree)
      .then_with(|| a.node.id.cmp(&b.node.id))
  });
  hits.truncate(HUB_LIMIT);
  hits
}

fn finish(mut cycles: Vec<CycleHit>, limit: usize) -> CycleHits {
  for cycle in &mut cycles {
    cycle.nodes.sort_by(|a, b| a.id.cmp(&b.id));
    cycle.edges.sort_by(|a, b| {
      (&a.src, &a.dst, &a.kind)
        .cmp(&(&b.src, &b.dst, &b.kind))
        .then_with(|| a.confidence.total_cmp(&b.confidence))
        .then_with(|| a.source_line.cmp(&b.source_line))
    });
  }
  cycles.sort_by(|a, b| {
    b.nodes.len().cmp(&a.nodes.len()).then_with(|| {
      let a_id = a.nodes.first().map(|node| node.id.as_str()).unwrap_or("");
      let b_id = b.nodes.first().map(|node| node.id.as_str()).unwrap_or("");
      a_id.cmp(b_id)
    })
  });
  let omitted_by_limit = cycles.len().saturating_sub(limit);
  cycles.truncate(limit);
  CycleHits {
    cycles,
    omitted_by_limit,
  }
}
