//! Workspace links: several `graph.db` files, joined by a separate link artifact.
//!
//! The databases are never merged and node ids are never prefixed (ADR-020).
//! `ctxspan workspace link` writes `.ctxspan/workspace.json`, an artifact of
//! `CrossLink` pairs. `impact --workspace` walks those links in memory.
//!
//! Matching is exact on ids only. Weak signals (generic env names, `/health`,
//! `public.users`, route ↔ route) are ignored or explicit-only; every response
//! stays advisory and never claims a service is safe.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use ctxspan_config::workspace::{LinkKind, WorkspaceConfig};

use crate::graph::Node;
use crate::hash::content_hash;
use crate::store::GraphStore;

pub const WORKSPACE_SCHEMA: &str = "ctxspan.workspace.v1";
pub const WORKSPACE_VERSION: u32 = 1;
/// Cross-repo hops from the changed repository (`A -> B -> C` is 2).
pub const MAX_CROSS_LINK_HOPS: usize = 3;
/// Peer impact walks started in other repositories.
pub const MAX_CROSS_STARTS: usize = 200;
/// Safety cap on links in one artifact.
pub const MAX_LINKS_TOTAL: usize = 5_000;
/// Safety cap on links considered for one node (hub topics).
pub const MAX_LINKS_PER_NODE: usize = 50;
/// Evidence sites stored per endpoint.
pub const MAX_SITES_PER_ENDPOINT: usize = 20;
/// Links older than this are reported stale (same hour as `STALE_INDEX_AFTER_SECONDS`).
pub const STALE_LINK_SECONDS: u64 = 60 * 60;

/// Node kinds that participate in auto-matching.
pub const LINK_NODE_KINDS: &[&str] = &[
  "topic",
  "queue",
  "exchange",
  "env",
  "route",
  "http_call",
  "table",
  "collection",
  "ch_table",
  "gql",
  "pkg",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkSite {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub line: Option<u32>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub usage: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkEndpoint {
  pub root: String,
  pub repo: String,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub roles: Vec<String>,
  /// The node this endpoint is (route vs http_call, topic, …). Omitted when it
  /// equals the link id.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub node: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub sites: Vec<LinkSite>,
  /// Package link only: files that import the package.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub importer_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CrossLink {
  pub kind: LinkKind,
  pub id: String,
  pub confidence: f32,
  pub evidence: String,
  pub explicit: bool,
  #[serde(
    default = "default_direction",
    skip_serializing_if = "is_both_direction"
  )]
  pub direction: String,
  /// Explicit link only: direction endpoints (`from_to` / `to_from`).
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub from_root: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub to_root: Option<String>,
  pub endpoints: Vec<LinkEndpoint>,
}

fn default_direction() -> String {
  "both".to_owned()
}

fn is_both_direction(value: &String) -> bool {
  value == "both"
}

impl CrossLink {
  pub fn roots(&self) -> BTreeSet<&str> {
    self
      .endpoints
      .iter()
      .map(|endpoint| endpoint.root.as_str())
      .collect()
  }

  pub fn endpoint(&self, root: &str) -> Option<&LinkEndpoint> {
    self.endpoints.iter().find(|endpoint| endpoint.root == root)
  }

  pub fn has_role(&self, root: &str, role: &str) -> bool {
    self
      .endpoint(root)
      .is_some_and(|endpoint| endpoint.roles.iter().any(|value| value == role))
  }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RepoStamp {
  pub name: String,
  pub root: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub config: Option<String>,
  pub graph_db: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub package: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub indexed_at: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub commit: Option<String>,
  pub nodes: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub index_age_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IgnoredLink {
  pub kind: LinkKind,
  pub id: String,
  pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkWarning {
  pub kind: String,
  pub id: String,
  pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceSummary {
  pub repos: usize,
  pub links: usize,
  pub by_kind: BTreeMap<String, usize>,
  pub explicit: usize,
  pub ignored: usize,
  pub warnings: usize,
  pub partial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceArtifact {
  pub schema: String,
  pub version: u32,
  pub config: String,
  pub config_hash: String,
  pub generated_at: i64,
  pub generator: String,
  pub repos: Vec<RepoStamp>,
  pub links: Vec<CrossLink>,
  pub ignored: Vec<IgnoredLink>,
  pub warnings: Vec<LinkWarning>,
  pub summary: WorkspaceSummary,
}

/// One repository's link candidates, built from its `GraphStore`.
#[derive(Debug, Clone)]
pub struct CandidateSet {
  pub repo: String,
  pub root: String,
  pub package: Option<String>,
  pub nodes: Vec<CandidateNode>,
}

#[derive(Debug, Clone)]
pub struct CandidateNode {
  pub id: String,
  pub kind: String,
  pub roles: Vec<String>,
  pub sites: Vec<LinkSite>,
  pub importer_paths: Vec<String>,
  /// True when `sites` hit `MAX_SITES_PER_ENDPOINT` and usages were dropped.
  pub sites_truncated: bool,
}

/// What `workspace link` resolved before the repo stamps are attached.
#[derive(Debug, Clone, Default)]
pub struct ResolvedLinks {
  pub links: Vec<CrossLink>,
  pub ignored: Vec<IgnoredLink>,
  pub warnings: Vec<LinkWarning>,
  pub partial: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStatus {
  Fresh,
  Stale,
  Missing,
  Invalid,
  StaleCommits,
}

impl LinkStatus {
  pub fn as_str(self) -> &'static str {
    match self {
      LinkStatus::Fresh => "fresh",
      LinkStatus::Stale => "stale",
      LinkStatus::Missing => "missing",
      LinkStatus::Invalid => "invalid",
      LinkStatus::StaleCommits => "stale_commits",
    }
  }

  pub fn is_fresh(self) -> bool {
    matches!(self, LinkStatus::Fresh)
  }
}

#[derive(Debug, Clone)]
pub struct ArtifactCheck {
  pub status: LinkStatus,
  pub reason: Option<String>,
  pub artifact: Option<WorkspaceArtifact>,
}

/// `(root, id)` → link indexes. Both the link id and every endpoint node id map
/// to the link, so a route or http_call endpoint resolves from either side.
#[derive(Debug, Default)]
pub struct LinkIndex {
  pub links: Vec<CrossLink>,
  by_node: HashMap<(String, String), Vec<usize>>,
}

impl LinkIndex {
  pub fn from_artifact(artifact: &WorkspaceArtifact) -> Self {
    Self::from_links(&artifact.links)
  }

  pub fn from_links(links: &[CrossLink]) -> Self {
    let mut by_node: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (index, link) in links.iter().enumerate() {
      for endpoint in &link.endpoints {
        let mut ids = vec![link.id.clone()];
        if let Some(node) = &endpoint.node {
          ids.push(node.clone());
        }
        for site in &endpoint.sites {
          if let Some(id) = &site.id {
            ids.push(id.clone());
          }
        }
        for id in ids {
          let entry = by_node.entry((endpoint.root.clone(), id)).or_default();
          if !entry.contains(&index) {
            entry.push(index);
          }
        }
      }
    }
    for entry in by_node.values_mut() {
      entry.sort_unstable();
      entry.truncate(MAX_LINKS_PER_NODE);
    }
    Self {
      links: links.to_vec(),
      by_node,
    }
  }

  pub fn links_for(&self, root: &str, id: &str) -> impl Iterator<Item = &CrossLink> {
    self
      .by_node
      .get(&(root.to_owned(), id.to_owned()))
      .into_iter()
      .flatten()
      .filter_map(|index| self.links.get(*index))
  }

  pub fn is_empty(&self) -> bool {
    self.links.is_empty()
  }
}

// ---------------------------------------------------------------------------
// Candidate extraction
// ---------------------------------------------------------------------------

fn site_from_edge(neighbor: &Node, edge: &crate::graph::Edge, usage: &str) -> LinkSite {
  LinkSite {
    id: Some(neighbor.id.clone()),
    path: neighbor.path.clone().or_else(|| edge.source_path.clone()),
    line: edge.source_line.or(neighbor.line),
    usage: vec![usage.to_owned()],
  }
}

/// Returns `true` when the site was dropped because the endpoint already has
/// `MAX_SITES_PER_ENDPOINT` sites (callers turn that into a warning).
fn push_site(sites: &mut Vec<LinkSite>, site: LinkSite) -> bool {
  if sites.iter().any(|existing| {
    existing.id == site.id && existing.path == site.path && existing.line == site.line
  }) {
    return false;
  }
  if sites.len() < MAX_SITES_PER_ENDPOINT {
    sites.push(site);
    false
  } else {
    true
  }
}

fn node_site(node: &Node, usage: &str) -> LinkSite {
  LinkSite {
    id: Some(node.id.clone()),
    path: node.path.clone(),
    line: node.line,
    usage: vec![usage.to_owned()],
  }
}

/// Build candidates from one repository. One `nodes_of_kinds` query plus
/// per-node edge lookups; ids stay unprefixed (ADR-020).
pub fn build_candidates(store: &GraphStore) -> Result<Vec<CandidateNode>> {
  let nodes = store.nodes_of_kinds(LINK_NODE_KINDS)?;
  let mut out = Vec::new();
  for node in nodes {
    let mut roles: BTreeSet<&'static str> = BTreeSet::new();
    let mut sites: Vec<LinkSite> = Vec::new();
    let mut importer_paths: Vec<String> = Vec::new();
    let mut sites_truncated = false;

    match node.kind.as_str() {
      "topic" | "queue" | "exchange" => {
        for (edge, neighbor) in store.edges_in(&node.id, "PUBLISHES")? {
          roles.insert("producer");
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "PUBLISHES"));
        }
        for (edge, neighbor) in store.edges_in(&node.id, "CONSUMES")? {
          roles.insert("consumer");
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "CONSUMES"));
        }
        for (edge, neighbor) in store.edges_in(&node.id, "BINDS")? {
          roles.insert("consumer");
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "BINDS"));
        }
        if node.kind == "exchange" {
          for (edge, neighbor) in store.edges_out(&node.id, "BINDS")? {
            roles.insert("producer");
            sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "BINDS"));
          }
        }
        if roles.is_empty() {
          sites_truncated |= push_site(&mut sites, node_site(&node, ""));
        }
      }
      "env" => {
        for (edge, neighbor) in store.edges_in(&node.id, "READS")? {
          roles.insert("reader");
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "READS"));
        }
        if roles.is_empty() {
          sites_truncated |= push_site(&mut sites, node_site(&node, ""));
        }
      }
      "table" | "collection" | "ch_table" => {
        for (edge, neighbor) in store.edges_in(&node.id, "READS")? {
          roles.insert("reader");
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "READS"));
        }
        for (edge, neighbor) in store.edges_in(&node.id, "WRITES")? {
          roles.insert("writer");
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "WRITES"));
        }
        if roles.is_empty() {
          sites_truncated |= push_site(&mut sites, node_site(&node, ""));
        }
      }
      "route" => {
        roles.insert("server");
        for (edge, neighbor) in store.edges_out(&node.id, "HANDLES")? {
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "HANDLES"));
        }
        if sites.is_empty() {
          sites_truncated |= push_site(&mut sites, node_site(&node, ""));
        }
      }
      "http_call" => {
        roles.insert("client");
        for (edge, neighbor) in store.edges_in(&node.id, "CALLS")? {
          sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "CALLS"));
        }
        sites_truncated |= push_site(&mut sites, node_site(&node, ""));
      }
      // A GraphQL operation is a server field when it has resolvers and a
      // client document when the app only consumes it. The id
      // (`gql:Query.users`) is the contract, so it links FE↔BE without a
      // shared HTTP route. A nested field (3+ segments, ADR-035) is always a
      // server-side field of its root: it may reach data directly (P-38), so
      // only a 2-segment id without RESOLVES is a client site.
      "gql" => {
        let resolves = store.edges_out(&node.id, "RESOLVES")?;
        if resolves.is_empty() && crate::graph::is_root_gql_id(&node.id) {
          roles.insert("client");
          for (edge, neighbor) in store.edges_in(&node.id, "CALLS")? {
            sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "CALLS"));
          }
        } else {
          roles.insert("server");
          for (edge, neighbor) in resolves {
            sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "RESOLVES"));
          }
          if !crate::graph::is_root_gql_id(&node.id) {
            for (edge, neighbor) in store.edges_out(&node.id, "READS")? {
              sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "READS"));
            }
            for (edge, neighbor) in store.edges_out(&node.id, "WRITES")? {
              sites_truncated |= push_site(&mut sites, site_from_edge(&neighbor, &edge, "WRITES"));
            }
          }
        }
        sites_truncated |= push_site(&mut sites, node_site(&node, ""));
      }
      "pkg" => {
        for edge in store.edges_of_kind("IMPORTS")? {
          if edge.dst != node.id {
            continue;
          }
          roles.insert("importer");
          let path = edge
            .source_path
            .clone()
            .or_else(|| edge.src.strip_prefix("file:").map(str::to_owned));
          if let Some(path) = path {
            if !importer_paths.contains(&path) {
              importer_paths.push(path);
            }
          }
          push_site(
            &mut sites,
            LinkSite {
              id: Some(edge.src.clone()),
              path: edge.source_path.clone(),
              line: edge.source_line,
              usage: vec!["IMPORTS".to_owned()],
            },
          );
        }
        if roles.is_empty() {
          continue;
        }
      }
      _ => continue,
    }

    importer_paths.sort();
    sites.sort_by(|a, b| {
      (
        a.path.as_deref().unwrap_or(""),
        a.line.unwrap_or(0),
        a.id.as_deref(),
      )
        .cmp(&(
          b.path.as_deref().unwrap_or(""),
          b.line.unwrap_or(0),
          b.id.as_deref(),
        ))
    });
    out.push(CandidateNode {
      id: node.id,
      kind: node.kind,
      roles: roles.into_iter().map(str::to_owned).collect(),
      sites,
      importer_paths,
      sites_truncated,
    });
  }
  Ok(out)
}

/// One repository descriptor plus its candidates.
pub fn candidate_set(
  repo: &str,
  root: &str,
  package: Option<&str>,
  store: &GraphStore,
) -> Result<CandidateSet> {
  Ok(CandidateSet {
    repo: repo.to_owned(),
    root: root.to_owned(),
    package: package.map(str::to_owned),
    nodes: build_candidates(store)?,
  })
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

fn normalize_http_path(path: &str) -> String {
  let mut path = path.trim().replace('\\', "/");
  while path.contains("//") {
    path = path.replace("//", "/");
  }
  if path.len() > 1 && path.ends_with('/') {
    path.pop();
  }
  if path.is_empty() {
    "/".to_owned()
  } else if path.starts_with('/') {
    path
  } else {
    format!("/{path}")
  }
}

fn parse_http_node(id: &str) -> Option<(String, String)> {
  let rest = id
    .strip_prefix("route:")
    .or_else(|| id.strip_prefix("http_call:"))?;
  let (method, path) = rest.split_once(' ')?;
  Some((method.to_owned(), normalize_http_path(path)))
}

fn canonical_http_id(method: &str, path: &str) -> String {
  format!("http:{} {}", method, normalize_http_path(path))
}

fn http_id_of(id: &str) -> Option<String> {
  let (method, path) = parse_http_node(id)?;
  Some(canonical_http_id(&method, &path))
}

fn data_qualifier(kind: &str, id: &str) -> String {
  let rest = id.strip_prefix(&format!("{kind}:")).unwrap_or(id);
  match rest.split_once('.') {
    Some((qualifier, _)) => qualifier.to_owned(),
    None => {
      if kind == "table" {
        "public".to_owned()
      } else {
        "default".to_owned()
      }
    }
  }
}

fn data_is_default(kind: &str, id: &str) -> bool {
  matches!(data_qualifier(kind, id).as_str(), "public" | "default")
}

fn ignored_route(path: &str, ignore: &[String]) -> bool {
  ignore.iter().any(|entry| entry == path)
}

fn route_path_segments(path: &str) -> Vec<&str> {
  path.split('/').filter(|part| !part.is_empty()).collect()
}

fn http_auto_allowed(path: &str) -> bool {
  let segments = route_path_segments(path);
  segments.len() >= 2
    || segments
      .first()
      .is_some_and(|first| matches!(*first, "api" | "v1" | "v2" | "internal" | "graphql"))
}

#[derive(Default)]
struct EndpointDraft {
  repo: String,
  root: String,
  roles: BTreeSet<String>,
  node: Option<String>,
  sites: Vec<LinkSite>,
  importer_paths: Vec<String>,
}

impl EndpointDraft {
  fn add_role(&mut self, role: &str) {
    self.roles.insert(role.to_owned());
  }

  fn finish(self) -> LinkEndpoint {
    LinkEndpoint {
      root: self.root,
      repo: self.repo,
      roles: self.roles.into_iter().collect(),
      node: self.node,
      sites: self.sites,
      importer_paths: self.importer_paths,
    }
  }
}

fn endpoint_for_node(set: &CandidateSet, candidate: &CandidateNode) -> EndpointDraft {
  EndpointDraft {
    repo: set.repo.clone(),
    root: set.root.clone(),
    roles: candidate.roles.iter().cloned().collect(),
    node: Some(candidate.id.clone()),
    sites: candidate.sites.clone(),
    importer_paths: candidate.importer_paths.clone(),
  }
}

fn role_guard_ok(kind: LinkKind, endpoints: &[EndpointDraft]) -> bool {
  if !matches!(
    kind,
    LinkKind::Queue | LinkKind::Exchange | LinkKind::Rabbit
  ) {
    return true;
  }
  let producers: HashSet<&str> = endpoints
    .iter()
    .filter(|endpoint| endpoint.roles.contains("producer"))
    .map(|endpoint| endpoint.root.as_str())
    .collect();
  let consumers: HashSet<&str> = endpoints
    .iter()
    .filter(|endpoint| endpoint.roles.contains("consumer"))
    .map(|endpoint| endpoint.root.as_str())
    .collect();
  producers
    .iter()
    .any(|producer| consumers.iter().any(|consumer| consumer != producer))
}

/// A suppression id may be written as a node id (`route:POST /api/users`,
/// `http_call:…`) while the link id is canonical (`http:POST /api/users`).
fn suppression_matches(
  suppression: &ctxspan_config::workspace::LinkSuppression,
  link: &CrossLink,
) -> bool {
  if suppression.id == link.id {
    return true;
  }
  suppression.kind == LinkKind::Http
    && http_id_of(&suppression.id).as_deref() == Some(link.id.as_str())
}

fn confidence_for(kind: LinkKind) -> f32 {
  match kind {
    LinkKind::Topic => 0.90,
    LinkKind::Package => 0.85,
    LinkKind::Http => 0.70,
    LinkKind::Gql => 0.80,
    LinkKind::Env | LinkKind::Data | LinkKind::Queue | LinkKind::Exchange => 0.60,
    LinkKind::Rabbit | LinkKind::Route => 1.0,
  }
}

fn evidence_for(kind: LinkKind, endpoints: &[LinkEndpoint], id: &str) -> String {
  let repos: Vec<&str> = endpoints
    .iter()
    .map(|endpoint| endpoint.repo.as_str())
    .collect();
  let roles: Vec<String> = endpoints
    .iter()
    .map(|endpoint| format!("{}: {}", endpoint.repo, endpoint.roles.join(",")))
    .collect();
  format!(
    "exact {} id `{id}` in {} repos ({}); roles {}",
    kind,
    endpoints.len(),
    repos.join(", "),
    roles.join("; ")
  )
}

fn kind_for_node(kind: &str) -> Option<LinkKind> {
  match kind {
    "topic" => Some(LinkKind::Topic),
    "queue" => Some(LinkKind::Queue),
    "exchange" => Some(LinkKind::Exchange),
    "env" => Some(LinkKind::Env),
    "table" | "collection" | "ch_table" => Some(LinkKind::Data),
    "gql" => Some(LinkKind::Gql),
    "pkg" => Some(LinkKind::Package),
    "route" | "http_call" => Some(LinkKind::Http),
    _ => None,
  }
}

fn push_ignored(ignored: &mut Vec<IgnoredLink>, kind: LinkKind, id: &str, reason: &str) {
  let entry = IgnoredLink {
    kind,
    id: id.to_owned(),
    reason: reason.to_owned(),
  };
  if !ignored.iter().any(|existing| {
    existing.kind == entry.kind && existing.id == entry.id && existing.reason == entry.reason
  }) {
    ignored.push(entry);
  }
}

fn push_warning(warnings: &mut Vec<LinkWarning>, kind: &str, id: &str, reason: &str) {
  let entry = LinkWarning {
    kind: kind.to_owned(),
    id: id.to_owned(),
    reason: reason.to_owned(),
  };
  if !warnings.iter().any(|existing| {
    existing.kind == entry.kind && existing.id == entry.id && existing.reason == entry.reason
  }) {
    warnings.push(entry);
  }
}

/// Auto-match candidates by exact id, then apply explicit links and suppress.
pub fn resolve_links(config: &WorkspaceConfig, sets: &[CandidateSet]) -> Result<ResolvedLinks> {
  let mut ignored: Vec<IgnoredLink> = Vec::new();
  let mut warnings: Vec<LinkWarning> = Vec::new();
  let mut partial = false;

  // repo name → set (for explicit resolution and package providers).
  let by_repo: BTreeMap<&str, &CandidateSet> =
    sets.iter().map(|set| (set.repo.as_str(), set)).collect();

  struct Group {
    id: String,
    endpoints: BTreeMap<String, EndpointDraft>,
    sites_truncated: bool,
  }
  let mut groups: BTreeMap<(LinkKind, String), Group> = BTreeMap::new();

  for set in sets {
    for candidate in &set.nodes {
      let Some(kind) = kind_for_node(&candidate.kind) else {
        continue;
      };
      if kind == LinkKind::Package {
        continue;
      }
      if (kind == LinkKind::Topic && !config.link.topic)
        || (kind == LinkKind::Env && !config.link.env)
        || (kind == LinkKind::Data && !config.link.data)
        || (kind == LinkKind::Queue && !config.link.queue)
        || (kind == LinkKind::Exchange && !config.link.exchange)
        || (kind == LinkKind::Gql && !config.link.gql)
        || (kind == LinkKind::Http && !config.link.http)
      {
        continue;
      }

      let (group_id, endpoint_node) = match kind {
        LinkKind::Http => {
          let Some(http_id) = http_id_of(&candidate.id) else {
            continue;
          };
          let Some((_, path)) = parse_http_node(&candidate.id) else {
            continue;
          };
          if ignored_route(&path, &config.ignore.route) {
            push_ignored(&mut ignored, kind, &http_id, "generic_path");
            continue;
          }
          if candidate.kind == "route" && !http_auto_allowed(&path) {
            push_ignored(&mut ignored, kind, &http_id, "single_segment");
            continue;
          }
          (http_id, Some(candidate.id.clone()))
        }
        LinkKind::Env => {
          let name = candidate
            .id
            .strip_prefix("env:")
            .unwrap_or(&candidate.id)
            .to_owned();
          if config.ignore.env.iter().any(|entry| entry == &name) {
            push_ignored(&mut ignored, kind, &candidate.id, "generic_name");
            continue;
          }
          (candidate.id.clone(), None)
        }
        LinkKind::Data => {
          if !config.link.data_include_default && data_is_default(&candidate.kind, &candidate.id) {
            push_ignored(&mut ignored, kind, &candidate.id, "default_qualifier");
            continue;
          }
          if config
            .ignore
            .data
            .iter()
            .any(|entry| entry == &candidate.id)
          {
            push_ignored(&mut ignored, kind, &candidate.id, "ignored_name");
            continue;
          }
          (candidate.id.clone(), None)
        }
        LinkKind::Topic | LinkKind::Queue | LinkKind::Exchange => {
          let name = candidate
            .id
            .split_once(':')
            .map(|(_, rest)| rest)
            .unwrap_or(&candidate.id);
          if config.ignore.topic.iter().any(|entry| entry == name) {
            push_ignored(&mut ignored, kind, &candidate.id, "ignored_name");
            continue;
          }
          (candidate.id.clone(), None)
        }
        LinkKind::Gql => (candidate.id.clone(), None),
        _ => continue,
      };

      let group = groups.entry((kind, group_id)).or_insert_with(|| Group {
        id: String::new(),
        endpoints: BTreeMap::new(),
        sites_truncated: false,
      });
      group.sites_truncated |= candidate.sites_truncated;
      if group.id.is_empty() {
        group.id = if kind == LinkKind::Http {
          group_id_for_http(&candidate.id)
        } else {
          candidate.id.clone()
        };
      }
      let root = set.root.clone();
      let draft = group
        .endpoints
        .entry(root)
        .or_insert_with(|| EndpointDraft {
          repo: set.repo.clone(),
          root: set.root.clone(),
          ..EndpointDraft::default()
        });
      for role in &candidate.roles {
        draft.add_role(role);
      }
      if draft.node.is_none() {
        draft.node = endpoint_node;
      }
      for site in &candidate.sites {
        push_site(&mut draft.sites, site.clone());
      }
    }
  }

  let mut links: Vec<CrossLink> = Vec::new();
  for ((kind, _), group) in groups {
    let endpoints: Vec<EndpointDraft> = group.endpoints.into_values().collect();
    let roots: BTreeSet<&str> = endpoints
      .iter()
      .map(|endpoint| endpoint.root.as_str())
      .collect();
    if roots.len() < 2 {
      continue;
    }
    if kind == LinkKind::Http {
      let server_roots: BTreeSet<&str> = endpoints
        .iter()
        .filter(|endpoint| endpoint.roles.contains("server"))
        .map(|endpoint| endpoint.root.as_str())
        .collect();
      let client_roots: BTreeSet<&str> = endpoints
        .iter()
        .filter(|endpoint| endpoint.roles.contains("client"))
        .map(|endpoint| endpoint.root.as_str())
        .collect();
      if client_roots.is_empty() {
        continue;
      }
      if server_roots.is_empty() {
        push_warning(
          &mut warnings,
          "http",
          &group.id,
          "no_server_route; add an explicit http link",
        );
        continue;
      }
      if server_roots.len() > 1 {
        push_warning(
          &mut warnings,
          "http",
          &group.id,
          "ambiguous_server: route defined in more than one repo; use an explicit link",
        );
        continue;
      }
    }
    if !role_guard_ok(kind, &endpoints) {
      continue;
    }
    let confidence = confidence_for(kind);
    if confidence < config.link.min_confidence {
      push_ignored(&mut ignored, kind, &group.id, "below_min_confidence");
      continue;
    }
    let mut endpoints: Vec<LinkEndpoint> =
      endpoints.into_iter().map(EndpointDraft::finish).collect();
    for endpoint in &mut endpoints {
      endpoint.roles.sort();
      endpoint.sites.sort_by(|a, b| {
        (
          a.path.as_deref().unwrap_or(""),
          a.line.unwrap_or(0),
          a.id.as_deref(),
        )
          .cmp(&(
            b.path.as_deref().unwrap_or(""),
            b.line.unwrap_or(0),
            b.id.as_deref(),
          ))
      });
    }
    endpoints
      .sort_by(|a, b| (a.repo.as_str(), a.root.as_str()).cmp(&(b.repo.as_str(), b.root.as_str())));
    let id = if kind == LinkKind::Http {
      // Group id was `http:METHOD path`; store it as the link id.
      let (_, canonical) = endpoints
        .iter()
        .find_map(|endpoint| {
          endpoint
            .node
            .as_deref()
            .and_then(http_id_of)
            .map(|id| (endpoint.root.clone(), id))
        })
        .unwrap_or_default();
      if canonical.is_empty() {
        continue;
      }
      canonical
    } else {
      group.id
    };
    let evidence = evidence_for(kind, &endpoints, &id);
    if group.sites_truncated {
      push_warning(
        &mut warnings,
        kind.as_str(),
        &id,
        "sites_truncated: only the first 20 usages per endpoint are listed",
      );
    }
    links.push(CrossLink {
      kind,
      id,
      confidence,
      evidence,
      explicit: false,
      direction: "both".to_owned(),
      from_root: None,
      to_root: None,
      endpoints,
    });
  }

  // --- package links: importer → provider repo (repo-level) -----------------
  if config.link.package {
    let providers: BTreeMap<String, &CandidateSet> = sets
      .iter()
      .filter(|set| set.package.is_some())
      .map(|set| (format!("pkg:{}", set.package.as_deref().unwrap()), set))
      .collect();
    for set in sets {
      for candidate in &set.nodes {
        if candidate.kind != "pkg" {
          continue;
        }
        let Some(provider) = providers.get(candidate.id.as_str()) else {
          push_ignored(
            &mut ignored,
            LinkKind::Package,
            &candidate.id,
            "no_provider",
          );
          continue;
        };
        if provider.root == set.root {
          continue;
        }
        if confidence_for(LinkKind::Package) < config.link.min_confidence {
          push_ignored(
            &mut ignored,
            LinkKind::Package,
            &candidate.id,
            "below_min_confidence",
          );
          continue;
        }
        let importer = LinkEndpoint {
          root: set.root.clone(),
          repo: set.repo.clone(),
          roles: vec!["importer".to_owned()],
          node: Some(candidate.id.clone()),
          sites: candidate.sites.clone(),
          importer_paths: candidate.importer_paths.clone(),
        };
        let provider_endpoint = LinkEndpoint {
          root: provider.root.clone(),
          repo: provider.repo.clone(),
          roles: vec!["provider".to_owned()],
          node: Some(format!("repo:{}", provider.repo)),
          sites: Vec::new(),
          importer_paths: Vec::new(),
        };
        links.push(CrossLink {
          kind: LinkKind::Package,
          id: candidate.id.clone(),
          confidence: confidence_for(LinkKind::Package),
          evidence: format!(
            "package `{}` is provided by repo `{}` and imported in `{}`",
            candidate.id, provider.repo, set.repo
          ),
          explicit: false,
          direction: "from_to".to_owned(),
          from_root: Some(set.root.clone()),
          to_root: Some(provider.root.clone()),
          endpoints: vec![importer, provider_endpoint],
        });
        if candidate.sites_truncated {
          push_warning(
            &mut warnings,
            LinkKind::Package.as_str(),
            &candidate.id,
            "sites_truncated: only the first 20 usages per endpoint are listed",
          );
        }
      }
    }
  }

  // --- explicit links -------------------------------------------------------
  for explicit in &config.links {
    let (from_node, to_node, link_id) = explicit_nodes(explicit)?;
    let from_set = by_repo.get(explicit.from_root.as_str()).ok_or_else(|| {
      anyhow::anyhow!(
        "workspace link `{}` from_root `{}` is not loaded",
        explicit.kind,
        explicit.from_root
      )
    })?;
    let to_set = by_repo.get(explicit.to_root.as_str()).ok_or_else(|| {
      anyhow::anyhow!(
        "workspace link `{}` to_root `{}` is not loaded",
        explicit.kind,
        explicit.to_root
      )
    })?;
    let from_candidate = find_candidate(from_set, &from_node).ok_or_else(|| {
      anyhow::anyhow!(
        "workspace link `{}`: `{}` not found in repo `{}`; run ctxspan index",
        explicit.kind,
        from_node,
        explicit.from_root
      )
    })?;
    let to_candidate = find_candidate(to_set, &to_node).ok_or_else(|| {
      anyhow::anyhow!(
        "workspace link `{}`: `{}` not found in repo `{}`; run ctxspan index",
        explicit.kind,
        to_node,
        explicit.to_root
      )
    })?;
    if from_set.root == to_set.root {
      bail!(
        "workspace link `{}` connects repo `{}` to itself; explicit links must cross repositories",
        explicit.kind,
        explicit.from_root
      );
    }

    let from_endpoint = endpoint_for_node(from_set, from_candidate);
    let to_endpoint = endpoint_for_node(to_set, to_candidate);

    if let Some(existing) = links
      .iter_mut()
      .find(|link| link.kind == explicit.kind && link.id == link_id)
    {
      existing.explicit = true;
      existing.confidence = explicit.confidence;
      existing.direction = explicit.direction.as_str().to_owned();
      existing.from_root = Some(from_set.root.clone());
      existing.to_root = Some(to_set.root.clone());
      existing.evidence = format!(
        "explicit {} link {} -> {}; {}",
        explicit.kind, from_node, to_node, existing.evidence
      );
      upsert_endpoint(&mut existing.endpoints, from_endpoint);
      upsert_endpoint(&mut existing.endpoints, to_endpoint);
    } else {
      let endpoints = vec![from_endpoint.finish(), to_endpoint.finish()];
      links.push(CrossLink {
        kind: explicit.kind,
        id: link_id,
        confidence: explicit.confidence,
        evidence: format!(
          "explicit {} link {} -> {}",
          explicit.kind, from_node, to_node
        ),
        explicit: true,
        direction: explicit.direction.as_str().to_owned(),
        from_root: Some(from_set.root.clone()),
        to_root: Some(to_set.root.clone()),
        endpoints,
      });
    }
  }

  // --- suppress -------------------------------------------------------------
  links.retain(|link| {
    for suppression in &config.suppress {
      if suppression.kind != link.kind || !suppression_matches(suppression, link) {
        continue;
      }
      if link.explicit {
        continue;
      }
      let roots_ok = match (&suppression.from_root, &suppression.to_root) {
        (None, None) => true,
        (from, to) => {
          let from_path = from.as_deref().and_then(|name| {
            config
              .repos
              .iter()
              .find(|repo| repo.name == name)
              .map(|repo| repo.root.display().to_string())
          });
          let to_path = to.as_deref().and_then(|name| {
            config
              .repos
              .iter()
              .find(|repo| repo.name == name)
              .map(|repo| repo.root.display().to_string())
          });
          (from.is_none()
            || from_path
              .as_deref()
              .is_some_and(|path| link.roots().contains(path)))
            && (to.is_none()
              || to_path
                .as_deref()
                .is_some_and(|path| link.roots().contains(path)))
        }
      };
      if roots_ok {
        return false;
      }
    }
    true
  });

  links.sort_by(|a, b| {
    (
      a.kind.order(),
      a.id.as_str(),
      a.endpoints.first().map(|e| e.repo.as_str()).unwrap_or(""),
    )
      .cmp(&(
        b.kind.order(),
        b.id.as_str(),
        b.endpoints.first().map(|e| e.repo.as_str()).unwrap_or(""),
      ))
  });
  if links.len() > MAX_LINKS_TOTAL {
    links.truncate(MAX_LINKS_TOTAL);
    partial = true;
  }
  ignored.sort_by(|a, b| (a.kind.order(), a.id.as_str()).cmp(&(b.kind.order(), b.id.as_str())));
  ignored.dedup_by(|a, b| a.kind == b.kind && a.id == b.id && a.reason == b.reason);
  warnings.sort_by(|a, b| (a.kind.as_str(), a.id.as_str()).cmp(&(b.kind.as_str(), b.id.as_str())));

  Ok(ResolvedLinks {
    links,
    ignored,
    warnings,
    partial,
  })
}

fn group_id_for_http(node_id: &str) -> String {
  http_id_of(node_id).unwrap_or_else(|| node_id.to_owned())
}

fn explicit_nodes(
  explicit: &ctxspan_config::workspace::ExplicitLink,
) -> Result<(String, String, String)> {
  if explicit.kind == LinkKind::Http {
    let from_http = http_id_of(&explicit.from)
      .or_else(|| canonical_http_from_plain(&explicit.from))
      .ok_or_else(|| {
        anyhow::anyhow!(
          "workspace http link `from` must be `route:METHOD path`, `http_call:METHOD path`, or `http:METHOD path`; got `{}`",
          explicit.from
        )
      })?;
    let to_http = http_id_of(&explicit.to)
      .or_else(|| canonical_http_from_plain(&explicit.to))
      .ok_or_else(|| {
        anyhow::anyhow!(
          "workspace http link `to` must be `route:METHOD path`, `http_call:METHOD path`, or `http:METHOD path`; got `{}`",
          explicit.to
        )
      })?;
    if from_http != to_http {
      bail!(
        "workspace http link must name the same method/path on both sides; got `{}` and `{}`",
        from_http,
        to_http
      );
    }
    return Ok((explicit.from.clone(), explicit.to.clone(), from_http));
  }
  if explicit.kind == LinkKind::Rabbit || explicit.kind == LinkKind::Route {
    let id = format!("{} -> {}", explicit.from, explicit.to);
    return Ok((explicit.from.clone(), explicit.to.clone(), id));
  }
  if explicit.from != explicit.to {
    bail!(
      "workspace {} link must use the same id on both sides; got `{}` and `{}`",
      explicit.kind,
      explicit.from,
      explicit.to
    );
  }
  Ok((
    explicit.from.clone(),
    explicit.to.clone(),
    explicit.from.clone(),
  ))
}

fn canonical_http_from_plain(value: &str) -> Option<String> {
  if let Some(rest) = value.strip_prefix("http:") {
    let (method, path) = rest.split_once(' ')?;
    return Some(canonical_http_id(method, path));
  }
  None
}

fn find_candidate<'a>(set: &'a CandidateSet, node: &str) -> Option<&'a CandidateNode> {
  let wanted_http = http_id_of(node);
  set.nodes.iter().find(|candidate| {
    if candidate.id == node {
      return true;
    }
    match (&wanted_http, http_id_of(&candidate.id)) {
      (Some(wanted), Some(other)) => wanted == &other,
      _ => false,
    }
  })
}

fn upsert_endpoint(endpoints: &mut Vec<LinkEndpoint>, draft: EndpointDraft) {
  let finished = draft.finish();
  if let Some(existing) = endpoints
    .iter_mut()
    .find(|endpoint| endpoint.root == finished.root)
  {
    for role in finished.roles {
      if !existing.roles.contains(&role) {
        existing.roles.push(role);
      }
    }
    if existing.node.is_none() {
      existing.node = finished.node;
    }
    for site in finished.sites {
      if !existing
        .sites
        .iter()
        .any(|s| s.id == site.id && s.path == site.path && s.line == site.line)
      {
        if existing.sites.len() < MAX_SITES_PER_ENDPOINT {
          existing.sites.push(site);
        }
      }
    }
  } else {
    endpoints.push(finished);
  }
}

// ---------------------------------------------------------------------------
// Artifact
// ---------------------------------------------------------------------------

/// Canonical projection used for `config_hash`; the artifact path and comments
/// are not part of it.
pub fn config_hash(config: &WorkspaceConfig) -> Result<String> {
  let projection = serde_json::json!({
    "version": config.version,
    "repos": config.repos.iter().map(|repo| serde_json::json!({
      "name": repo.name,
      "root": repo.root,
      "package": repo.package,
    })).collect::<Vec<_>>(),
    "links": config.links,
    "suppress": config.suppress,
    "ignore": config.ignore,
    "link": config.link,
  });
  let canonical = serde_json::to_vec(&projection)?;
  Ok(format!("blake3:{}", content_hash(&canonical)))
}

pub fn now_seconds() -> i64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_secs() as i64)
    .unwrap_or(0)
}

pub fn age_seconds(indexed_at: Option<i64>) -> Option<u64> {
  indexed_at.map(|timestamp| {
    let now = now_seconds();
    // Clamp: a future `indexed_at` (clock skew) must read as 0, not as a huge
    // wrapped `u64`.
    now.saturating_sub(timestamp).max(0) as u64
  })
}

/// `git -C root rev-parse HEAD`; `None` when git or the repo is absent.
pub fn head_commit(root: &Path) -> Option<String> {
  let output = Command::new("git")
    .arg("-C")
    .arg(root)
    .args(["rev-parse", "HEAD"])
    .output()
    .ok()?;
  if !output.status.success() {
    return None;
  }
  let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
  if text.is_empty() {
    None
  } else {
    Some(text)
  }
}

pub fn repo_stamp(
  name: &str,
  root: &Path,
  config: Option<&Path>,
  graph_db: &Path,
  package: Option<&str>,
  store: &GraphStore,
) -> Result<RepoStamp> {
  let indexed_at = store.max_indexed_at()?;
  Ok(RepoStamp {
    name: name.to_owned(),
    root: root.display().to_string(),
    config: config.map(|path| path.display().to_string()),
    graph_db: graph_db.display().to_string(),
    package: package.map(str::to_owned),
    indexed_at,
    commit: head_commit(root),
    nodes: store.node_count()?,
    index_age_seconds: age_seconds(indexed_at),
  })
}

pub fn build_artifact(
  config: &WorkspaceConfig,
  config_path: &Path,
  sets: &[CandidateSet],
  stamps: Vec<RepoStamp>,
  generated_at: i64,
) -> Result<WorkspaceArtifact> {
  let resolved = resolve_links(config, sets)?;
  let mut summary = WorkspaceSummary {
    repos: stamps.len(),
    links: resolved.links.len(),
    explicit: resolved.links.iter().filter(|link| link.explicit).count(),
    ignored: resolved.ignored.len(),
    warnings: resolved.warnings.len(),
    partial: resolved.partial,
    ..WorkspaceSummary::default()
  };
  for link in &resolved.links {
    *summary
      .by_kind
      .entry(link.kind.as_str().to_owned())
      .or_default() += 1;
  }
  Ok(WorkspaceArtifact {
    schema: WORKSPACE_SCHEMA.to_owned(),
    version: WORKSPACE_VERSION,
    config: config_path.display().to_string(),
    config_hash: config_hash(config)?,
    generated_at,
    generator: format!("ctxspan {}", env!("CARGO_PKG_VERSION")),
    repos: stamps,
    links: resolved.links,
    ignored: resolved.ignored,
    warnings: resolved.warnings,
    summary,
  })
}

impl WorkspaceArtifact {
  pub fn load(path: &Path) -> Result<Self> {
    let content = fs::read_to_string(path)
      .with_context(|| format!("read workspace artifact {}", path.display()))?;
    let artifact: Self = serde_json::from_str(&content)
      .with_context(|| format!("parse workspace artifact {}", path.display()))?;
    if artifact.schema != WORKSPACE_SCHEMA {
      bail!(
        "workspace artifact {} has schema `{}`, expected `{WORKSPACE_SCHEMA}`; run ctxspan workspace link",
        path.display(),
        artifact.schema
      );
    }
    if artifact.version > WORKSPACE_VERSION {
      bail!(
        "artifact v{} is newer than this binary (v{WORKSPACE_VERSION}); run a newer ctxspan or delete {}",
        artifact.version,
        path.display()
      );
    }
    Ok(artifact)
  }

  pub fn write(&self, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent)
        .with_context(|| format!("create directory {}", parent.display()))?;
    }
    let content = serde_json::to_string_pretty(self)?;
    fs::write(path, content)
      .with_context(|| format!("write workspace artifact {}", path.display()))?;
    Ok(())
  }

  pub fn link_index(&self) -> LinkIndex {
    LinkIndex::from_artifact(self)
  }

  pub fn link_age_seconds(&self) -> Option<u64> {
    if self.generated_at <= 0 {
      return None;
    }
    Some(now_seconds().saturating_sub(self.generated_at).max(0) as u64)
  }
}

/// Compare an artifact on disk with the live config + repo stamps.
pub fn check_artifact(
  artifact_path: &Path,
  config: &WorkspaceConfig,
  config_path: &Path,
  current: &[RepoStamp],
) -> Result<ArtifactCheck> {
  if !artifact_path.is_file() {
    return Ok(ArtifactCheck {
      status: LinkStatus::Missing,
      reason: Some("workspace artifact not built yet; run ctxspan workspace link".to_owned()),
      artifact: None,
    });
  }
  let artifact = match WorkspaceArtifact::load(artifact_path) {
    Ok(artifact) => artifact,
    Err(error) => {
      return Ok(ArtifactCheck {
        status: LinkStatus::Invalid,
        reason: Some(format!(
          "{error}; run ctxspan workspace link to rebuild the artifact"
        )),
        artifact: None,
      });
    }
  };
  let expected_hash = config_hash(config)?;
  if artifact.config_hash != expected_hash {
    return Ok(ArtifactCheck {
      status: LinkStatus::Stale,
      reason: Some("workspace config changed".to_owned()),
      artifact: Some(artifact),
    });
  }
  if artifact.config != config_path.display().to_string() {
    return Ok(ArtifactCheck {
      status: LinkStatus::Invalid,
      reason: Some(format!(
        "workspace artifact points at {}, expected {}",
        artifact.config,
        config_path.display()
      )),
      artifact: Some(artifact),
    });
  }
  let artifact_repos: BTreeMap<&str, &RepoStamp> = artifact
    .repos
    .iter()
    .map(|stamp| (stamp.name.as_str(), stamp))
    .collect();
  let current_repos: BTreeMap<&str, &RepoStamp> = current
    .iter()
    .map(|stamp| (stamp.name.as_str(), stamp))
    .collect();
  if artifact_repos.keys().collect::<Vec<_>>() != current_repos.keys().collect::<Vec<_>>() {
    return Ok(ArtifactCheck {
      status: LinkStatus::Invalid,
      reason: Some("workspace repositories changed".to_owned()),
      artifact: Some(artifact),
    });
  }

  let mut stale_commit: Option<String> = None;
  let mut oldest: Option<i64> = None;
  for (name, stamp) in &current_repos {
    let Some(old) = artifact_repos.get(name) else {
      continue;
    };
    if old.root != stamp.root {
      return Ok(ArtifactCheck {
        status: LinkStatus::Invalid,
        reason: Some(format!(
          "repo `{name}` root moved; run ctxspan workspace link"
        )),
        artifact: Some(artifact),
      });
    }
    if old.indexed_at != stamp.indexed_at {
      return Ok(ArtifactCheck {
        status: LinkStatus::Stale,
        reason: Some(format!("repo `{name}` index changed (indexed_at)")),
        artifact: Some(artifact),
      });
    }
    if old.commit != stamp.commit && old.commit.is_some() && stamp.commit.is_some() {
      stale_commit.get_or_insert_with(|| name.to_string());
    }
    if let Some(timestamp) = stamp.indexed_at {
      oldest = Some(oldest.map_or(timestamp, |value| value.min(timestamp)));
    }
  }
  if let Some(name) = stale_commit {
    return Ok(ArtifactCheck {
      status: LinkStatus::StaleCommits,
      reason: Some(format!(
        "repo `{name}` commit moved without reindexing; run ctxspan index"
      )),
      artifact: Some(artifact),
    });
  }
  if let Some(age) = age_seconds(oldest) {
    if age > STALE_LINK_SECONDS {
      return Ok(ArtifactCheck {
        status: LinkStatus::Stale,
        reason: Some(format!(
          "workspace links are {age}s old, past {STALE_LINK_SECONDS}s; run ctxspan workspace link"
        )),
        artifact: Some(artifact),
      });
    }
  }
  Ok(ArtifactCheck {
    status: LinkStatus::Fresh,
    reason: None,
    artifact: Some(artifact),
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use ctxspan_config::workspace::{LinkDirection, LinkSuppression, WorkspaceRepoConfig};

  fn node(id: &str, kind: &str, roles: &[&str]) -> CandidateNode {
    CandidateNode {
      id: id.to_owned(),
      kind: kind.to_owned(),
      roles: roles.iter().map(|role| (*role).to_owned()).collect(),
      sites: Vec::new(),
      importer_paths: Vec::new(),
      sites_truncated: false,
    }
  }

  fn set(repo: &str, root: &str, package: Option<&str>, nodes: Vec<CandidateNode>) -> CandidateSet {
    CandidateSet {
      repo: repo.to_owned(),
      root: root.to_owned(),
      package: package.map(str::to_owned),
      nodes,
    }
  }

  fn config(repos: &[(&str, &str)]) -> WorkspaceConfig {
    WorkspaceConfig {
      repos: repos
        .iter()
        .map(|(name, root)| WorkspaceRepoConfig {
          name: (*name).to_owned(),
          root: std::path::PathBuf::from(root),
          config: None,
          package: None,
        })
        .collect(),
      ..WorkspaceConfig::default()
    }
  }

  fn two_repos() -> WorkspaceConfig {
    config(&[("api", "/tmp/api"), ("worker", "/tmp/worker")])
  }

  #[test]
  fn topic_exact_links_producer_and_consumer() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("topic:user.created", "topic", &["producer"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("topic:user.created", "topic", &["consumer"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    assert_eq!(resolved.links.len(), 1);
    let link = &resolved.links[0];
    assert_eq!(link.kind, LinkKind::Topic);
    assert_eq!(link.id, "topic:user.created");
    assert!((link.confidence - 0.9).abs() < f32::EPSILON);
    assert!(link.has_role("/tmp/api", "producer"));
    assert!(link.has_role("/tmp/worker", "consumer"));
  }

  #[test]
  fn env_link_and_generic_env_ignored() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("env:USER_REGION", "env", &["reader"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![
          node("env:USER_REGION", "env", &["reader"]),
          node("env:PORT", "env", &["reader"]),
        ],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    assert!(resolved.links.iter().any(|link| {
      link.kind == LinkKind::Env
        && link.id == "env:USER_REGION"
        && (link.confidence - 0.6).abs() < f32::EPSILON
    }));
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.id == "env:PORT" && ignored.reason == "generic_name"));
  }

  #[test]
  fn http_one_server_links_and_two_servers_warn() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("route:POST /api/users", "route", &["server"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("http_call:POST /api/users", "http_call", &["client"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    let link = resolved
      .links
      .iter()
      .find(|link| link.kind == LinkKind::Http)
      .expect("http link");
    assert_eq!(link.id, "http:POST /api/users");
    assert!((link.confidence - 0.7).abs() < f32::EPSILON);

    let three = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("route:POST /api/users", "route", &["server"])],
      ),
      set(
        "other",
        "/tmp/other",
        None,
        vec![node("route:POST /api/users", "route", &["server"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("http_call:POST /api/users", "http_call", &["client"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &three).unwrap();
    assert!(!resolved
      .links
      .iter()
      .any(|link| link.kind == LinkKind::Http));
    assert!(resolved
      .warnings
      .iter()
      .any(|warning| warning.reason.starts_with("ambiguous_server")));
  }

  #[test]
  fn http_ignores_health_and_single_segment_route() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("route:GET /users", "route", &["server"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![
          node("http_call:GET /users", "http_call", &["client"]),
          node("http_call:GET /health", "http_call", &["client"]),
        ],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    assert!(resolved.links.is_empty());
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.id == "http:GET /health" && ignored.reason == "generic_path"));
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.id == "http:GET /users" && ignored.reason == "single_segment"));
  }

  #[test]
  fn data_default_qualifier_is_off_by_default() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![
          node("table:app.users", "table", &["reader"]),
          node("table:public.users", "table", &["reader"]),
        ],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![
          node("table:app.users", "table", &["writer"]),
          node("table:public.users", "table", &["writer"]),
        ],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    let data: Vec<_> = resolved
      .links
      .iter()
      .filter(|link| link.kind == LinkKind::Data)
      .map(|link| link.id.as_str())
      .collect();
    assert_eq!(data, vec!["table:app.users"]);
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.id == "table:public.users" && ignored.reason == "default_qualifier"));

    let mut config = two_repos();
    config.link.data_include_default = true;
    let resolved = resolve_links(&config, &sets).unwrap();
    assert!(resolved
      .links
      .iter()
      .any(|link| link.kind == LinkKind::Data && link.id == "table:public.users"));
  }

  #[test]
  fn package_links_importer_to_declared_provider() {
    let mut provider = node("pkg:@acme/worker", "pkg", &["importer"]);
    provider.importer_paths = vec!["src/server.ts".to_owned()];
    let sets = vec![
      set("api", "/tmp/api", None, vec![provider]),
      set("worker", "/tmp/worker", Some("@acme/worker"), Vec::new()),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    let link = resolved
      .links
      .iter()
      .find(|link| link.kind == LinkKind::Package)
      .expect("package link");
    assert_eq!(link.id, "pkg:@acme/worker");
    assert!((link.confidence - 0.85).abs() < f32::EPSILON);
    assert!(link.has_role("/tmp/api", "importer"));
    assert!(link.has_role("/tmp/worker", "provider"));

    let sets = vec![set(
      "api",
      "/tmp/api",
      None,
      vec![node("pkg:@acme/worker", "pkg", &["importer"])],
    )];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.kind == LinkKind::Package && ignored.reason == "no_provider"));
  }

  #[test]
  fn explicit_link_overrides_confidence_and_direction() {
    let mut config = two_repos();
    config.links.push(ctxspan_config::workspace::ExplicitLink {
      kind: LinkKind::Env,
      from: "env:USER_REGION".to_owned(),
      from_root: "api".to_owned(),
      to: "env:USER_REGION".to_owned(),
      to_root: "worker".to_owned(),
      confidence: 1.0,
      direction: LinkDirection::FromTo,
    });
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("env:USER_REGION", "env", &["reader"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("env:USER_REGION", "env", &["reader"])],
      ),
    ];
    let resolved = resolve_links(&config, &sets).unwrap();
    let link = resolved
      .links
      .iter()
      .find(|link| link.id == "env:USER_REGION")
      .expect("explicit env link");
    assert!(link.explicit);
    assert!((link.confidence - 1.0).abs() < f32::EPSILON);
    assert_eq!(link.direction, "from_to");
    assert_eq!(link.from_root.as_deref(), Some("/tmp/api"));
    assert_eq!(link.to_root.as_deref(), Some("/tmp/worker"));
  }

  #[test]
  fn suppress_survives_auto_matching() {
    let mut config = two_repos();
    config.suppress.push(LinkSuppression {
      kind: LinkKind::Env,
      id: "env:USER_REGION".to_owned(),
      from_root: None,
      to_root: None,
    });
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("env:USER_REGION", "env", &["reader"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("env:USER_REGION", "env", &["reader"])],
      ),
    ];
    let resolved = resolve_links(&config, &sets).unwrap();
    assert!(!resolved
      .links
      .iter()
      .any(|link| link.id == "env:USER_REGION"));
  }

  #[test]
  fn links_are_sorted_deterministically() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![
          node("topic:user.created", "topic", &["producer"]),
          node("env:USER_REGION", "env", &["reader"]),
          node("table:app.users", "table", &["writer"]),
        ],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![
          node("topic:user.created", "topic", &["consumer"]),
          node("env:USER_REGION", "env", &["reader"]),
          node("table:app.users", "table", &["reader"]),
        ],
      ),
    ];
    let first = resolve_links(&two_repos(), &sets).unwrap();
    let second = resolve_links(&two_repos(), &sets).unwrap();
    let ids: Vec<_> = first.links.iter().map(|link| link.id.as_str()).collect();
    assert_eq!(
      ids,
      vec!["topic:user.created", "env:USER_REGION", "table:app.users"]
    );
    let ids2: Vec<_> = second.links.iter().map(|link| link.id.as_str()).collect();
    assert_eq!(ids, ids2);
  }

  #[test]
  fn queue_and_exchange_use_producer_consumer_guard() {
    // Two consumers of the same queue: no link (role guard).
    let consumers = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("queue:jobs", "queue", &["consumer"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("queue:jobs", "queue", &["consumer"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &consumers).unwrap();
    assert!(resolved.links.is_empty(), "{:?}", resolved.links);

    let producer_consumer = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("queue:jobs", "queue", &["producer"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("queue:jobs", "queue", &["consumer"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &producer_consumer).unwrap();
    let queue = resolved
      .links
      .iter()
      .find(|link| link.kind == LinkKind::Queue)
      .expect("queue link");
    assert_eq!(queue.id, "queue:jobs");
    assert!((queue.confidence - 0.6).abs() < f32::EPSILON);

    // Exchange: producer via BINDS out, consumer via BINDS in → 0.60.
    let exchanges = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("exchange:orders", "exchange", &["producer"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("exchange:orders", "exchange", &["consumer"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &exchanges).unwrap();
    let exchange = resolved
      .links
      .iter()
      .find(|link| link.kind == LinkKind::Exchange)
      .expect("exchange link");
    assert!((exchange.confidence - 0.6).abs() < f32::EPSILON);
  }

  #[test]
  fn explicit_rabbit_and_route_links() {
    let mut config = two_repos();
    config.links.push(ctxspan_config::workspace::ExplicitLink {
      kind: LinkKind::Rabbit,
      from: "queue:orders-raw".to_owned(),
      from_root: "api".to_owned(),
      to: "queue:orders".to_owned(),
      to_root: "worker".to_owned(),
      confidence: 1.0,
      direction: LinkDirection::FromTo,
    });
    config.links.push(ctxspan_config::workspace::ExplicitLink {
      kind: LinkKind::Route,
      from: "route:GET /internal/sync".to_owned(),
      from_root: "api".to_owned(),
      to: "route:GET /internal/sync".to_owned(),
      to_root: "worker".to_owned(),
      confidence: 1.0,
      direction: LinkDirection::Both,
    });
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![
          node("queue:orders-raw", "queue", &["producer"]),
          node("route:GET /internal/sync", "route", &["server"]),
        ],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![
          node("queue:orders", "queue", &["consumer"]),
          node("route:GET /internal/sync", "route", &["server"]),
        ],
      ),
    ];
    let resolved = resolve_links(&config, &sets).unwrap();
    let rabbit = resolved
      .links
      .iter()
      .find(|link| link.kind == LinkKind::Rabbit)
      .expect("explicit rabbit link");
    assert_eq!(rabbit.id, "queue:orders-raw -> queue:orders");
    assert!(rabbit.explicit);
    assert!((rabbit.confidence - 1.0).abs() < f32::EPSILON);
    assert_eq!(rabbit.direction, "from_to");
    let route = resolved
      .links
      .iter()
      .find(|link| link.kind == LinkKind::Route)
      .expect("explicit route link");
    assert!(route.explicit);
    assert_eq!(route.direction, "both");
  }

  #[test]
  fn http_suppression_accepts_node_id_spellings() {
    for id in [
      "http:POST /api/users",
      "route:POST /api/users",
      "http_call:POST /api/users",
    ] {
      let mut config = two_repos();
      config.suppress.push(LinkSuppression {
        kind: LinkKind::Http,
        id: id.to_owned(),
        from_root: None,
        to_root: None,
      });
      let sets = vec![
        set(
          "api",
          "/tmp/api",
          None,
          vec![node("route:POST /api/users", "route", &["server"])],
        ),
        set(
          "worker",
          "/tmp/worker",
          None,
          vec![node("http_call:POST /api/users", "http_call", &["client"])],
        ),
      ];
      let resolved = resolve_links(&config, &sets).unwrap();
      assert!(
        resolved.links.is_empty(),
        "suppression `{id}` left {:?}",
        resolved.links
      );
    }
  }

  #[test]
  fn min_confidence_filters_weak_links() {
    let mut config = two_repos();
    config.link.min_confidence = 0.95;
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![
          node("topic:user.created", "topic", &["producer"]),
          node("env:USER_REGION", "env", &["reader"]),
        ],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![
          node("topic:user.created", "topic", &["consumer"]),
          node("env:USER_REGION", "env", &["reader"]),
        ],
      ),
    ];
    let resolved = resolve_links(&config, &sets).unwrap();
    assert!(resolved.links.is_empty());
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.kind == LinkKind::Topic && ignored.reason == "below_min_confidence"));
    assert!(resolved
      .ignored
      .iter()
      .any(|ignored| ignored.kind == LinkKind::Env && ignored.reason == "below_min_confidence"));
  }

  #[test]
  fn truncated_sites_emit_a_warning() {
    let mut api = node("topic:user.created", "topic", &["producer"]);
    api.sites_truncated = true;
    let sets = vec![
      set("api", "/tmp/api", None, vec![api]),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("topic:user.created", "topic", &["consumer"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    assert!(resolved
      .warnings
      .iter()
      .any(|warning| warning.kind == "topic" && warning.reason.starts_with("sites_truncated")));
  }

  #[test]
  fn push_site_caps_and_reports_dropped_sites() {
    let mut sites = Vec::new();
    for index in 0..(MAX_SITES_PER_ENDPOINT + 3) {
      let dropped = push_site(
        &mut sites,
        LinkSite {
          id: Some(format!("fn:src/file{index}.ts#run")),
          path: Some(format!("src/file{index}.ts")),
          line: Some(1),
          usage: vec!["CALLS".to_owned()],
        },
      );
      assert_eq!(dropped, index >= MAX_SITES_PER_ENDPOINT, "index {index}");
    }
    assert_eq!(sites.len(), MAX_SITES_PER_ENDPOINT);
    // A duplicate inside the cap is not a truncation.
    let duplicate = sites[0].clone();
    assert!(!push_site(&mut sites, duplicate));
  }

  #[test]
  fn check_artifact_detects_config_hash_and_stale_commits() {
    let dir = std::env::temp_dir().join(format!("ctxspan-ws-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("ctxspan.workspace.yaml");
    std::fs::write(&config_path, "version: 1\n").unwrap();
    let config = two_repos();
    let now = now_seconds();
    let stamp = |name: &str, root: &str, commit: &str| RepoStamp {
      name: name.to_owned(),
      root: root.to_owned(),
      config: None,
      graph_db: format!("{root}/.ctxspan/graph.db"),
      package: None,
      indexed_at: Some(now),
      commit: Some(commit.to_owned()),
      nodes: 1,
      index_age_seconds: Some(0),
    };
    let artifact = build_artifact(
      &config,
      &config_path,
      &[],
      vec![
        stamp("api", "/tmp/api", "aaa"),
        stamp("worker", "/tmp/worker", "aaa"),
      ],
      now,
    )
    .unwrap();
    let artifact_path = dir.join("workspace.json");
    artifact.write(&artifact_path).unwrap();

    let fresh = check_artifact(
      &artifact_path,
      &config,
      &config_path,
      &[
        stamp("api", "/tmp/api", "aaa"),
        stamp("worker", "/tmp/worker", "aaa"),
      ],
    )
    .unwrap();
    assert_eq!(fresh.status, LinkStatus::Fresh, "{:?}", fresh.reason);

    let moved = check_artifact(
      &artifact_path,
      &config,
      &config_path,
      &[
        stamp("api", "/tmp/api", "bbb"),
        stamp("worker", "/tmp/worker", "aaa"),
      ],
    )
    .unwrap();
    assert_eq!(moved.status, LinkStatus::StaleCommits);
    assert!(moved.reason.unwrap().contains("commit moved"));

    let mut changed = config.clone();
    changed.ignore.env.push("AWS_REGION".to_owned());
    let hash = check_artifact(
      &artifact_path,
      &changed,
      &config_path,
      &[
        stamp("api", "/tmp/api", "aaa"),
        stamp("worker", "/tmp/worker", "aaa"),
      ],
    )
    .unwrap();
    assert_eq!(hash.status, LinkStatus::Stale);
    assert_eq!(hash.reason.as_deref(), Some("workspace config changed"));
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn future_indexed_at_reads_as_zero_age_and_is_fresh() {
    let future = now_seconds() + 5;
    assert_eq!(age_seconds(Some(future)), Some(0));
    assert_eq!(age_seconds(Some(now_seconds())), Some(0));

    let dir = std::env::temp_dir().join(format!("ctxspan-ws-future-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("ctxspan.workspace.yaml");
    std::fs::write(&config_path, "version: 1\n").unwrap();
    let config = two_repos();
    let stamp = |name: &str, root: &str| RepoStamp {
      name: name.to_owned(),
      root: root.to_owned(),
      config: None,
      graph_db: format!("{root}/.ctxspan/graph.db"),
      package: None,
      indexed_at: Some(future),
      commit: Some("aaa".to_owned()),
      nodes: 1,
      index_age_seconds: Some(0),
    };
    let artifact = build_artifact(
      &config,
      &config_path,
      &[],
      vec![stamp("api", "/tmp/api"), stamp("worker", "/tmp/worker")],
      future,
    )
    .unwrap();
    assert_eq!(artifact.link_age_seconds(), Some(0));
    let artifact_path = dir.join("workspace.json");
    artifact.write(&artifact_path).unwrap();
    let check = check_artifact(
      &artifact_path,
      &config,
      &config_path,
      &[stamp("api", "/tmp/api"), stamp("worker", "/tmp/worker")],
    )
    .unwrap();
    assert_eq!(check.status, LinkStatus::Fresh, "{:?}", check.reason);
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn artifact_json_roundtrip_preserves_links() {
    let sets = vec![
      set(
        "api",
        "/tmp/api",
        None,
        vec![node("topic:user.created", "topic", &["producer"])],
      ),
      set(
        "worker",
        "/tmp/worker",
        None,
        vec![node("topic:user.created", "topic", &["consumer"])],
      ),
    ];
    let resolved = resolve_links(&two_repos(), &sets).unwrap();
    let artifact = WorkspaceArtifact {
      schema: WORKSPACE_SCHEMA.to_owned(),
      version: WORKSPACE_VERSION,
      config: "ctxspan.workspace.yaml".to_owned(),
      config_hash: "blake3:test".to_owned(),
      generated_at: 1,
      generator: "ctxspan test".to_owned(),
      repos: Vec::new(),
      links: resolved.links,
      ignored: resolved.ignored,
      warnings: resolved.warnings,
      summary: WorkspaceSummary::default(),
    };
    let text = serde_json::to_string(&artifact).unwrap();
    let back: WorkspaceArtifact = serde_json::from_str(&text).unwrap();
    assert_eq!(artifact.links, back.links);
  }

  #[test]
  fn nested_gql_field_is_a_server_candidate() {
    use crate::extractor::ExtractResult;
    use crate::graph::{Edge, Node};

    let path = std::env::temp_dir().join(format!(
      "ctxspan-workspace-gql-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = std::fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    let candidate = |id: &str, kind: &str, path: &str| Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(id.rsplit([':', '#']).next().unwrap_or(id).to_owned()),
      path: Some(path.to_owned()),
      line: Some(5),
    };
    store
      .replace_all(
        &ExtractResult {
          nodes: vec![
            candidate("gql:Query.job", "gql", "src/schema/queries/job.js"),
            candidate("gql:Query.job.list", "gql", "src/schema/queries/job.js"),
            candidate(
              "fn:src/schema/queries/job.js#resolve",
              "fn",
              "src/schema/queries/job.js",
            ),
            candidate("collection:Job", "collection", "src/models/Job.js"),
            candidate("gql:Query.clientDoc", "gql", "src/app/queries.ts"),
            candidate("fn:src/app/page.tsx#useDoc", "fn", "src/app/page.tsx"),
          ],
          edges: vec![
            Edge::new(
              "gql:Query.job",
              "fn:src/schema/queries/job.js#resolve",
              "RESOLVES",
              0.9,
            ),
            Edge::new("gql:Query.job.list", "collection:Job", "READS", 0.85),
            Edge::new(
              "fn:src/app/page.tsx#useDoc",
              "gql:Query.clientDoc",
              "CALLS",
              0.9,
            ),
          ],
        },
        "test",
      )
      .unwrap();

    let candidates = build_candidates(&store).unwrap();
    let find = |id: &str| {
      candidates
        .iter()
        .find(|candidate| candidate.id == id)
        .unwrap_or_else(|| panic!("{id} not a candidate"))
    };
    let has_role =
      |candidate: &CandidateNode, role: &str| candidate.roles.iter().any(|own| own == role);

    // A nested field with a direct data edge belongs to the server.
    let nested = find("gql:Query.job.list");
    assert!(has_role(nested, "server"));
    assert!(!has_role(nested, "client"));
    assert!(nested
      .sites
      .iter()
      .any(|site| site.usage.iter().any(|usage| usage == "READS")));
    // The root keeps its RESOLVES role.
    assert!(has_role(find("gql:Query.job"), "server"));
    // A 2-segment document with no resolvers stays a client site.
    let client = find("gql:Query.clientDoc");
    assert!(has_role(client, "client"));
    assert!(!has_role(client, "server"));

    let _ = std::fs::remove_file(path);
  }
}
