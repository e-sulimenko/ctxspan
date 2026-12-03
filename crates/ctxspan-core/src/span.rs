//! Deterministic context package: anchors in text, then `find` + `blast_radius` or `route_to_data`.

use std::collections::HashSet;

use anyhow::{bail, Result};

use crate::memory::{DEFAULT_BLAST_RADIUS_DEPTH, DEFAULT_ROUTE_TO_DATA_DEPTH};
use crate::multi::MultiGraph;
use crate::query::{NodeRef, SubgraphEdgeRef, BLAST_RADIUS_ADVISORY};

/// Default node cap for one `span` package.
pub const DEFAULT_SPAN_BUDGET: usize = 40;
/// Hard cap so a plugin cannot ask for an unbounded package.
pub const MAX_SPAN_BUDGET: usize = 200;
const MAX_ANCHORS: usize = 8;
const MAX_ANCHOR_LEN: usize = 120;

const HTTP_METHODS: &[&str] = &["OPTIONS", "DELETE", "PATCH", "POST", "HEAD", "PUT", "GET"];

const NODE_KINDS: &[&str] = &[
  "collection",
  "component",
  "migration",
  "ch_column",
  "ch_table",
  "exchange",
  "binding",
  "column",
  "ch_mv",
  "topic",
  "queue",
  "slice",
  "class",
  "table",
  "route",
  "hook",
  "file",
  "env",
  "pkg",
  "mod",
  "gql",
  "fn",
];

const FILE_EXTS: &[&str] = &[
  "rs", "ts", "tsx", "js", "jsx", "sql", "prisma", "graphql", "gql",
];

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SpanResponse {
  pub anchors: Vec<String>,
  pub partial: bool,
  pub nodes: Vec<NodeRef>,
  pub edges: Vec<SubgraphEdgeRef>,
  /// Set when the package used incoming impact. Never claims a change is safe.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub advisory: Option<String>,
  /// Why a walk inside this package is not a complete impact. Empty when every walk was linked and fit the budget.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub limits: Vec<String>,
}

impl MultiGraph {
  /// Package for `text`. `Ok(None)` when nothing in the text resolves in the graph.
  pub fn span(
    &mut self,
    text: &str,
    budget: usize,
    root: Option<&str>,
  ) -> Result<Option<SpanResponse>> {
    if budget == 0 || budget > MAX_SPAN_BUDGET {
      bail!("span budget {budget} is outside 1..={MAX_SPAN_BUDGET}");
    }

    let extracted = extract_anchors(text);
    if extracted.is_empty() {
      return Ok(None);
    }

    let mut partial = extracted.len() > MAX_ANCHORS;
    let anchors: Vec<String> = extracted.into_iter().take(MAX_ANCHORS).collect();

    let mut used_anchors = Vec::new();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut seen_nodes = HashSet::new();
    let mut seen_edges = HashSet::new();
    let mut used_blast = false;
    let mut limits = Vec::new();

    for anchor in &anchors {
      if nodes.len() >= budget {
        partial = true;
        break;
      }

      let found = self.find(anchor, MAX_ANCHORS, root)?;
      if found.matches.is_empty() {
        if !looks_like_path(anchor) {
          continue;
        }
        let remaining = budget - nodes.len();
        let file_nodes = self.nodes_on_path(anchor, remaining + 1, root)?;
        if file_nodes.is_empty() {
          continue;
        }
        used_anchors.push(anchor.clone());
        if file_nodes.len() == 1 {
          let id = file_nodes[0].id.clone();
          let kind = file_nodes[0].kind.clone();
          walk_resolved(
            self,
            &id,
            &kind,
            remaining,
            root,
            &mut nodes,
            &mut edges,
            &mut seen_nodes,
            &mut seen_edges,
            budget,
            &mut partial,
            &mut used_blast,
            &mut limits,
          )?;
        } else {
          if file_nodes.len() > remaining {
            partial = true;
          }
          for node in file_nodes.into_iter().take(remaining) {
            push_node(&mut nodes, &mut seen_nodes, node);
          }
        }
        continue;
      }

      used_anchors.push(anchor.clone());
      if found.partial || found.matches.len() != 1 {
        partial = true;
        let remaining = budget - nodes.len();
        let extra = found.matches.len() > remaining;
        for node in found.matches.into_iter().take(remaining) {
          push_node(&mut nodes, &mut seen_nodes, node);
        }
        if extra {
          partial = true;
        }
        continue;
      }

      let id = found.matches[0].id.clone();
      let kind = found.matches[0].kind.clone();
      let remaining = budget - nodes.len();
      walk_resolved(
        self,
        &id,
        &kind,
        remaining,
        root,
        &mut nodes,
        &mut edges,
        &mut seen_nodes,
        &mut seen_edges,
        budget,
        &mut partial,
        &mut used_blast,
        &mut limits,
      )?;
    }

    if used_anchors.is_empty() || nodes.is_empty() {
      return Ok(None);
    }

    Ok(Some(SpanResponse {
      anchors: used_anchors,
      partial,
      nodes,
      edges,
      advisory: used_blast.then(|| BLAST_RADIUS_ADVISORY.to_owned()),
      limits,
    }))
  }
}

/// Anchors in first-seen order. Routes, node ids, paths, env names, and backtick symbols.
pub fn extract_anchors(text: &str) -> Vec<String> {
  let mut anchors = Vec::new();
  let mut i = 0;
  while i < text.len() {
    if !is_boundary(text, i) {
      i += next_char_len(text, i);
      continue;
    }
    let slice = &text[i..];
    if let Some((accepted, consumed)) = try_backtick(slice) {
      if let Some(anchor) = accepted {
        push_unique(&mut anchors, anchor);
      }
      i += consumed;
      continue;
    }
    if let Some(consumed) = try_url(slice) {
      i += consumed;
      continue;
    }
    if let Some((anchor, consumed)) = try_route(slice)
      .or_else(|| try_node_id(slice))
      .or_else(|| try_path(slice))
      .or_else(|| try_env(slice))
    {
      push_unique(&mut anchors, anchor);
      i += consumed;
      continue;
    }
    i += next_char_len(text, i);
  }
  anchors
}

fn walk_resolved(
  graphs: &mut MultiGraph,
  id: &str,
  kind: &str,
  remaining: usize,
  root: Option<&str>,
  nodes: &mut Vec<NodeRef>,
  edges: &mut Vec<SubgraphEdgeRef>,
  seen_nodes: &mut HashSet<String>,
  seen_edges: &mut HashSet<(String, String, String)>,
  budget: usize,
  partial: &mut bool,
  used_blast: &mut bool,
  limits: &mut Vec<String>,
) -> Result<()> {
  if remaining == 0 {
    *partial = true;
    return Ok(());
  }
  if kind == "route" || kind == "gql" {
    let resp = graphs.route_to_data(id, DEFAULT_ROUTE_TO_DATA_DEPTH, None, remaining, root)?;
    if resp.symbol.partial {
      *partial = true;
    }
    note_limits(limits, resp.omitted_by_limit, resp.unlinked);
    merge_subgraph(
      nodes, edges, seen_nodes, seen_edges, budget, partial, resp.nodes, resp.edges,
    );
    return Ok(());
  }

  *used_blast = true;
  let resp = graphs.blast_radius(id, DEFAULT_BLAST_RADIUS_DEPTH, None, remaining, root)?;
  if resp.symbol.partial {
    *partial = true;
  }
  note_limits(limits, resp.omitted_by_limit, resp.unlinked);
  merge_subgraph(
    nodes, edges, seen_nodes, seen_edges, budget, partial, resp.nodes, resp.edges,
  );
  if kind == "env" {
    let usage = graphs.env_usage(id, remaining, root)?;
    for node in usage.documented_in {
      if nodes.len() >= budget {
        *partial = true;
        break;
      }
      push_node(nodes, seen_nodes, node);
    }
  }
  Ok(())
}

fn note_limits(limits: &mut Vec<String>, omitted: usize, unlinked: Option<String>) {
  if omitted > 0 {
    let note = format!("omitted_by_limit: {omitted}");
    if !limits.contains(&note) {
      limits.push(note);
    }
  }
  if let Some(note) = unlinked {
    if !limits.contains(&note) {
      limits.push(note);
    }
  }
}

fn merge_subgraph(
  nodes: &mut Vec<NodeRef>,
  edges: &mut Vec<SubgraphEdgeRef>,
  seen_nodes: &mut HashSet<String>,
  seen_edges: &mut HashSet<(String, String, String)>,
  budget: usize,
  partial: &mut bool,
  walk_nodes: Vec<NodeRef>,
  walk_edges: Vec<SubgraphEdgeRef>,
) {
  for node in walk_nodes {
    if nodes.len() >= budget && !seen_nodes.contains(&node.id) {
      *partial = true;
      continue;
    }
    push_node(nodes, seen_nodes, node);
  }
  for edge in walk_edges {
    if !seen_nodes.contains(&edge.src) || !seen_nodes.contains(&edge.dst) {
      continue;
    }
    let key = (edge.src.clone(), edge.dst.clone(), edge.kind.clone());
    if seen_edges.insert(key) {
      edges.push(edge);
    }
  }
}

fn push_node(nodes: &mut Vec<NodeRef>, seen: &mut HashSet<String>, node: NodeRef) {
  if seen.insert(node.id.clone()) {
    nodes.push(node);
  }
}

fn push_unique(out: &mut Vec<String>, anchor: String) {
  if anchor.is_empty()
    || anchor.len() > MAX_ANCHOR_LEN
    || out.iter().any(|existing| existing == &anchor)
  {
    return;
  }
  out.push(anchor);
}

fn is_boundary(text: &str, index: usize) -> bool {
  if index == 0 {
    return true;
  }
  match text[..index].chars().next_back() {
    Some(ch) => !is_ident_continue(ch),
    None => true,
  }
}

fn is_ident_continue(ch: char) -> bool {
  ch.is_ascii_alphanumeric() || ch == '_'
}

fn next_char_len(text: &str, index: usize) -> usize {
  text[index..]
    .chars()
    .next()
    .map(|ch| ch.len_utf8())
    .unwrap_or(1)
}

fn try_backtick(slice: &str) -> Option<(Option<String>, usize)> {
  if !slice.starts_with('`') {
    return None;
  }
  let rest = &slice[1..];
  let end = rest.find('`')?;
  let inner = &rest[..end];
  if inner.contains('\n') {
    return None;
  }
  Some((accept_backtick(inner), end + 2))
}

fn accept_backtick(inner: &str) -> Option<String> {
  let inner = inner.trim();
  if inner.is_empty() || inner.len() > MAX_ANCHOR_LEN {
    return None;
  }
  if let Some((route, consumed)) = try_route(inner) {
    if consumed == inner.len() {
      return Some(route);
    }
  }
  if inner.chars().any(char::is_whitespace) {
    return None;
  }
  if let Some((id, consumed)) = try_node_id(inner) {
    if consumed == inner.len() {
      return Some(id);
    }
  }
  if let Some((path, consumed)) = try_path(inner) {
    if consumed == inner.len() {
      return Some(path);
    }
  }
  if is_symbol(inner) {
    return Some(inner.to_owned());
  }
  None
}

fn is_symbol(text: &str) -> bool {
  if text.len() < 2 || text.len() > MAX_ANCHOR_LEN {
    return false;
  }
  let mut chars = text.chars();
  let Some(first) = chars.next() else {
    return false;
  };
  if !(first.is_ascii_alphanumeric() || first == '_') {
    return false;
  }
  text
    .chars()
    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | '#'))
    && !text.ends_with([':', '.', '#'])
}

fn try_url(slice: &str) -> Option<usize> {
  let prefix = if slice.starts_with("https://") {
    "https://"
  } else if slice.starts_with("http://") {
    "http://"
  } else {
    return None;
  };
  let rest = &slice[prefix.len()..];
  let body = rest.find(char::is_whitespace).unwrap_or(rest.len());
  Some(prefix.len() + body)
}

fn try_route(slice: &str) -> Option<(String, usize)> {
  let method = HTTP_METHODS
    .iter()
    .copied()
    .find(|m| slice.starts_with(m))?;
  let after_method = &slice[method.len()..];
  let mut ws = 0usize;
  for ch in after_method.chars() {
    if ch == ' ' || ch == '\t' {
      ws += ch.len_utf8();
    } else {
      break;
    }
  }
  if ws == 0 {
    return None;
  }
  let path_and = &after_method[ws..];
  if !path_and.starts_with('/') {
    return None;
  }
  let path_len = path_and
    .char_indices()
    .find(|(_, ch)| {
      ch.is_whitespace() || matches!(ch, '`' | '"' | '\'' | ',' | ')' | ']' | '}' | '(')
    })
    .map(|(idx, _)| idx)
    .unwrap_or(path_and.len());
  if path_len <= 1 {
    return None;
  }
  let raw = &path_and[..path_len];
  let path = raw.trim_end_matches(['.', ';', ':']);
  if path.len() <= 1 {
    return None;
  }
  let anchor = format!("{method} {path}");
  if anchor.len() > MAX_ANCHOR_LEN {
    return None;
  }
  Some((anchor, method.len() + ws + path_len))
}

fn try_node_id(slice: &str) -> Option<(String, usize)> {
  let kind = NODE_KINDS.iter().copied().find(|kind| {
    slice.len() > kind.len()
      && slice.starts_with(kind)
      && slice.as_bytes().get(kind.len()) == Some(&b':')
  })?;
  let rest = &slice[kind.len() + 1..];
  if kind == "route" {
    let (route, consumed) = try_route(rest)?;
    let anchor = format!("route:{route}");
    if anchor.len() > MAX_ANCHOR_LEN {
      return None;
    }
    return Some((anchor, kind.len() + 1 + consumed));
  }
  let token_len = id_token_len(rest);
  if token_len == 0 {
    return None;
  }
  let raw = &slice[..kind.len() + 1 + token_len];
  let anchor = raw.trim_end_matches('.').to_owned();
  if anchor.len() <= kind.len() + 1 || anchor.len() > MAX_ANCHOR_LEN {
    return None;
  }
  Some((anchor, kind.len() + 1 + token_len))
}

fn id_token_len(text: &str) -> usize {
  text
    .find(|ch: char| {
      !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | '#' | '/' | '-'))
    })
    .unwrap_or(text.len())
}

fn try_path(slice: &str) -> Option<(String, usize)> {
  if slice.starts_with("http://") || slice.starts_with("https://") || slice.starts_with('/') {
    return None;
  }
  let token_len = slice
    .find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '_' | '-' | '@')))
    .unwrap_or(slice.len());
  if token_len < 3 {
    return None;
  }
  let raw = &slice[..token_len];
  let token = raw.trim_end_matches('.');
  if token.contains("://") || !token.contains('/') || token.starts_with('/') {
    return None;
  }
  let ext = token.rsplit('.').next()?;
  if !FILE_EXTS.contains(&ext) {
    return None;
  }
  if token.len() > MAX_ANCHOR_LEN {
    return None;
  }
  Some((token.to_owned(), token_len))
}

fn looks_like_path(anchor: &str) -> bool {
  try_path(anchor).is_some_and(|(_, consumed)| consumed == anchor.len())
}

fn try_env(slice: &str) -> Option<(String, usize)> {
  let token_len = slice
    .find(|ch: char| !(ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_'))
    .unwrap_or(slice.len());
  if token_len < 4 {
    return None;
  }
  let token = &slice[..token_len];
  if token.len() > MAX_ANCHOR_LEN || !token.contains('_') {
    return None;
  }
  let first = token.chars().next()?;
  if !first.is_ascii_uppercase() {
    return None;
  }
  Some((token.to_owned(), token_len))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::{Edge, Node};
  use crate::multi::GraphMeta;
  use crate::store::GraphStore;
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_db() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
      "ctxspan-span-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ))
  }

  #[test]
  fn extracts_routes_symbols_paths_and_env() {
    let text =
      "что сломается, если убрать `users.email` и JWT_SECRET на POST /api/users в src/main.rs";
    let anchors = extract_anchors(text);
    assert_eq!(
      anchors,
      vec![
        "users.email".to_owned(),
        "JWT_SECRET".to_owned(),
        "POST /api/users".to_owned(),
        "src/main.rs".to_owned(),
      ]
    );
  }

  #[test]
  fn prose_without_anchors_is_empty() {
    assert!(extract_anchors("почини логин, пожалуйста").is_empty());
    assert!(extract_anchors("see `почини логин` later").is_empty());
  }

  #[test]
  fn skips_urls_and_plain_words() {
    let anchors = extract_anchors("open https://example.com/a.rs and POSTING /nope then OK");
    assert!(anchors.is_empty(), "{anchors:?}");
  }

  #[test]
  fn reads_node_id_and_process_env() {
    let anchors = extract_anchors(
      "column:public.users.user_id and process.env.LOG_LEVEL plus route:GET /health.",
    );
    assert_eq!(
      anchors,
      vec![
        "column:public.users.user_id".to_owned(),
        "LOG_LEVEL".to_owned(),
        "route:GET /health".to_owned(),
      ]
    );
  }

  #[test]
  fn span_walks_route_env_and_stays_quiet() {
    let path = temp_db();
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            Node {
              id: "env:JWT_SECRET".into(),
              kind: "env".into(),
              name: Some("JWT_SECRET".into()),
              path: None,

              line: None,
            },
            Node {
              id: "file:.env.example".into(),
              kind: "file".into(),
              name: Some(".env.example".into()),
              path: Some(".env.example".into()),

              line: None,
            },
            Node {
              id: "fn:demo::verify".into(),
              kind: "fn".into(),
              name: Some("verify".into()),
              path: Some("src/lib.rs".into()),

              line: None,
            },
            Node {
              id: "route:POST /api/users".into(),
              kind: "route".into(),
              name: Some("POST /api/users".into()),
              path: Some("src/lib.rs".into()),

              line: None,
            },
            Node {
              id: "column:public.users.user_id".into(),
              kind: "column".into(),
              name: Some("user_id".into()),
              path: Some("migrations/001.sql".into()),

              line: None,
            },
            Node {
              id: "column:public.orders.user_id".into(),
              kind: "column".into(),
              name: Some("user_id".into()),
              path: Some("migrations/003.sql".into()),

              line: None,
            },
          ],
          edges: vec![
            Edge::new("file:.env.example", "env:JWT_SECRET", "DOCUMENTS", 0.9),
            Edge::new("fn:demo::verify", "env:JWT_SECRET", "READS", 0.9),
            Edge::new("route:POST /api/users", "fn:demo::verify", "HANDLES", 0.9),
            Edge::new(
              "fn:demo::verify",
              "column:public.users.user_id",
              "WRITES",
              0.8,
            ),
          ],
        },
        "test",
      )
      .unwrap();
    drop(store);

    let mut graphs = MultiGraph::open_metas(vec![GraphMeta {
      root: std::env::temp_dir(),
      config: path.with_extension("yaml"),
      graph_db: path.clone(),
    }])
    .unwrap();

    assert!(graphs
      .span("почини логин", DEFAULT_SPAN_BUDGET, None)
      .unwrap()
      .is_none());

    let env = graphs
      .span("rotate JWT_SECRET", DEFAULT_SPAN_BUDGET, None)
      .unwrap()
      .expect("env package");
    assert_eq!(env.anchors, vec!["JWT_SECRET".to_owned()]);
    assert!(env.nodes.iter().any(|n| n.id == "env:JWT_SECRET"));
    assert!(env.nodes.iter().any(|n| n.id == "fn:demo::verify"));
    assert!(env.nodes.iter().any(|n| n.id == "file:.env.example"));
    assert!(env.advisory.is_some());
    let rendered = serde_json::to_string(&env).unwrap();
    assert!(!rendered.contains("changeme"));

    let route = graphs
      .span("who handles POST /api/users", DEFAULT_SPAN_BUDGET, None)
      .unwrap()
      .expect("route package");
    assert!(route.nodes.iter().any(|n| n.id == "route:POST /api/users"));
    assert!(route.nodes.iter().any(|n| n.id == "fn:demo::verify"));
    assert!(route
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.user_id"));
    assert!(route.edges.iter().any(|e| e.kind == "HANDLES"));
    assert!(route.advisory.is_none());

    let ambiguous = graphs
      .span("touch `user_id`", DEFAULT_SPAN_BUDGET, None)
      .unwrap()
      .expect("ambiguous columns");
    assert!(ambiguous.partial);
    assert!(ambiguous.edges.is_empty());
    assert_eq!(ambiguous.nodes.len(), 2);

    let tight = graphs
      .span("JWT_SECRET", 1, None)
      .unwrap()
      .expect("budget 1");
    assert!(tight.partial);
    assert_eq!(tight.nodes.len(), 1);

    let err = graphs.span("JWT_SECRET", 0, None).unwrap_err();
    assert!(err.to_string().contains("budget"));

    let _ = fs::remove_file(path);
  }
}
