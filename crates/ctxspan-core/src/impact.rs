//! Change → possibly affected nodes.
//!
//! `blast_radius` only walks incoming edges, so a changed function never reaches
//! the tables and columns it writes. `impact` runs two passes from the nodes of
//! the changed files:
//!
//! * **A, dependents** — one shared incoming BFS (`MemoryGraph::blast_radius_many`):
//!   routes, components, callers, importers.
//! * **B, effects** — a short outgoing walk per seed, planned by `effect_plan`:
//!   what this code touches (data, env, topics).
//!
//! Data/env/topic nodes are **terminal**: they are reported, never expanded.
//! Otherwise a column reached by `WRITES` pulls in every other writer of that
//! column, which is "who else writes this", not "what this change affects".
//!
//! Nothing here claims a change is safe. Every response carries `advisory`,
//! unresolved inputs land in `unmatched_files`, and seeds without usable static
//! edges land in `unlinked`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use anyhow::{bail, Result};
use serde::Serialize;

use crate::graph::Node;
use crate::memory::{
  default_blast_radius_kinds, MemoryGraph, MultiWalk, WalkHit, DEFAULT_BLAST_RADIUS_DEPTH,
  MAX_NEIGHBORS_DEPTH,
};
use crate::query::{node_ref, unlinked_reason_kind, NodeRef};
use crate::store::GraphStore;
use crate::test_paths::is_test_source_path;

pub const IMPACT_SCHEMA: &str = "ctxspan.impact.v1";

pub const IMPACT_ADVISORY: &str =
  "Static analysis only. Files without graph nodes are listed in unmatched_files; \
   an empty affected list is not proof that nothing is affected.";

pub const DEFAULT_IMPACT_DEPTH: usize = DEFAULT_BLAST_RADIUS_DEPTH;
pub const MAX_IMPACT_LIMIT: usize = 500;
/// Internal traversal bound, independent of `--limit`: the walk discovers up to
/// this many candidates per pass, then severity-first ranking picks the page.
/// Keeps `--limit 1` from hiding a farther but louder target; the safety cap only
/// exists so a pathological graph cannot make one impact query unbounded.
pub const MAX_IMPACT_CANDIDATES: usize = 10_000;
/// A single changed file with more symbols than this is truncated (sets `partial`).
pub const MAX_SEEDS_PER_FILE: usize = 200;
/// Chain confidence below this loses one severity level (`<`, not `<=`).
pub const LOW_CONFIDENCE_THRESHOLD: f32 = 0.8;
/// How many ranked targets `checklist` carries (the page itself is not truncated).
pub const DEFAULT_CHECKLIST_LIMIT: usize = 10;

/// How loud a target is. Ordered `Low < Medium < High < Critical`, so a
/// `--fail-on high` gate matches `critical` too. Serialized as
/// `"low" | "medium" | "high" | "critical"` (same strings as before P-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImpactSeverity {
  Low,
  Medium,
  High,
  Critical,
}

impl ImpactSeverity {
  pub fn as_str(self) -> &'static str {
    match self {
      ImpactSeverity::Low => "low",
      ImpactSeverity::Medium => "medium",
      ImpactSeverity::High => "high",
      ImpactSeverity::Critical => "critical",
    }
  }

  /// One level quieter; `low` stays `low`.
  fn downgrade(self) -> Self {
    match self {
      ImpactSeverity::Critical => ImpactSeverity::High,
      ImpactSeverity::High => ImpactSeverity::Medium,
      ImpactSeverity::Medium => ImpactSeverity::Low,
      ImpactSeverity::Low => ImpactSeverity::Low,
    }
  }
}

impl std::fmt::Display for ImpactSeverity {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(self.as_str())
  }
}

/// Per-severity target counts of the returned page.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub struct SeverityCounts {
  pub critical: usize,
  pub high: usize,
  pub medium: usize,
  pub low: usize,
}

impl SeverityCounts {
  fn add(&mut self, severity: ImpactSeverity) {
    match severity {
      ImpactSeverity::Critical => self.critical += 1,
      ImpactSeverity::High => self.high += 1,
      ImpactSeverity::Medium => self.medium += 1,
      ImpactSeverity::Low => self.low += 1,
    }
  }
}

/// Kinds that become traversal starts. `file`/`mod` are the fallback; `migration`
/// and `gql_type` are never seeds (their only edges are DEFINES/CONTAINS, which
/// are not walked — the useful `table`/`column` nodes of the same file already are).
const SEED_KINDS: &[&str] = &[
  "route",
  "ui_route",
  "gql",
  "table",
  "column",
  "collection",
  "ch_table",
  "ch_column",
  "ch_mv",
  "mongo_field",
  "env",
  "topic",
  "queue",
  "exchange",
  "binding",
  "http_call",
  "component",
  "hook",
  "fn",
  "class",
  "struct",
  "enum",
  "trait",
  "impl",
  "const",
];

/// Kinds that are never reported as affected on their own.
const NOISE_KINDS: &[&str] = &[
  "file",
  "pkg",
  "crate",
  "migration",
  "gql_type",
  "gql_op",
  "test",
];

/// Echo of the request.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImpactQuery {
  pub files: Vec<String>,
  pub depth: usize,
  pub limit: usize,
  pub include_tests: bool,
  /// Directory relative paths are resolved against: CLI passes cwd, MCP the repo root.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub base_dir: Option<String>,
  /// Which providers produced `files`: `files` | `since` | `staged` | `working_tree` | `stdin`.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub sources: Vec<String>,
}

impl ImpactQuery {
  pub fn new(files: Vec<String>) -> Self {
    Self {
      files,
      depth: DEFAULT_IMPACT_DEPTH,
      limit: crate::query::DEFAULT_LIMIT,
      include_tests: false,
      base_dir: None,
      sources: Vec::new(),
    }
  }
}

/// How one input path landed on the graph.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImpactFile {
  pub input: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path: Option<String>,
  /// `exact` | `suffix` | `ambiguous` | `directory` | `none` | `test_excluded`
  pub matched_by: String,
  /// Nodes in the file, not only its seeds.
  pub nodes: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImpactTarget {
  pub node: NodeRef,
  /// Hops from the nearest seed.
  pub distance: usize,
  /// Id chain `[seed, …, parent]`; the target itself is not included.
  pub via: Vec<String>,
  /// Kind of the last edge (`WRITES`, `HANDLES`, …).
  #[serde(skip_serializing_if = "Option::is_none")]
  pub relation: Option<String>,
  /// One kind per hop, same length as `via`; last one equals `relation`.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub via_kinds: Vec<String>,
  /// `low` | `medium` | `high` | `critical`; see `severity_for` for the rules.
  pub severity: ImpactSeverity,
  /// Weakest edge confidence along the chain.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub confidence: Option<f32>,
  /// `dependent` (incoming edge) | `effect` (outgoing edge).
  pub direction: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub root: Option<String>,
  /// Reached through a workspace link, not through a local edge.
  #[serde(default, skip_serializing_if = "is_false")]
  pub cross_repo: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub link_kind: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub link_confidence: Option<f32>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub via_links: Vec<CrossLinkRef>,
}

fn is_false(value: &bool) -> bool {
  !*value
}

fn is_zero(value: &usize) -> bool {
  *value == 0
}

/// One workspace link on a cross-repo path (`topic:user.created`, …).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CrossLinkRef {
  pub kind: String,
  pub id: String,
  pub confidence: f32,
  pub from_root: String,
  pub to_root: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub from_repo: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub to_repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WorkspaceRepoView {
  pub name: String,
  pub root: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub indexed_at: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub commit: Option<String>,
  pub stale: bool,
}

/// Workspace block of an impact response. `repo`/`cross_repo` echo the request
/// here rather than on `ImpactQuery`, which keeps the single-graph echo stable.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WorkspaceImpactInfo {
  pub config: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub artifact: Option<String>,
  /// `artifact` | `live`
  pub source: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub links_built_at: Option<i64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub links_age_seconds: Option<u64>,
  pub links_available: usize,
  pub links_used: usize,
  pub cross_repo_targets: usize,
  pub repos: Vec<WorkspaceRepoView>,
  pub stale: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub stale_reason: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub warnings: Vec<String>,
  #[serde(default)]
  pub cycles_cut: usize,
  pub partial: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub repo: Option<String>,
  pub cross_repo: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ImpactSummary {
  pub files: usize,
  pub files_matched: usize,
  pub files_unmatched: usize,
  pub changed_nodes: usize,
  pub seeds: usize,
  pub affected_nodes: usize,
  pub routes: usize,
  pub gql: usize,
  pub tables: usize,
  pub columns: usize,
  pub collections: usize,
  pub ch_tables: usize,
  pub ch_columns: usize,
  pub env: usize,
  pub topics: usize,
  pub queues: usize,
  pub exchanges: usize,
  pub components: usize,
  pub hooks: usize,
  /// `fn` / `class` / `mod` — the structural tail.
  pub functions: usize,
  pub other: usize,
  pub partial: bool,
  pub omitted_by_limit: usize,
  /// Targets of the returned page grouped by severity.
  pub severity_counts: SeverityCounts,
  /// Loudest severity on the page; `None` for an empty page.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub worst_severity: Option<ImpactSeverity>,
  /// Weakest chain confidence on the page (`None` when no target has one).
  #[serde(skip_serializing_if = "Option::is_none")]
  pub min_confidence: Option<f32>,
  /// Median chain confidence on the page, rounded to 3 decimals.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub median_confidence: Option<f32>,
  /// Targets whose weakest chain confidence is below `LOW_CONFIDENCE_THRESHOLD`
  /// (one target = one weak chain, not one weak edge).
  pub low_confidence_edges: usize,
  /// How many targets on the page carry a confidence at all.
  pub confidence_samples: usize,
  /// Test targets hidden by the default `include_tests = false` filter
  /// (counted before `limit`, not page-derived).
  pub test_targets_excluded: usize,
  /// Targets reached through a workspace link (page-derived).
  #[serde(default, skip_serializing_if = "is_zero")]
  pub cross_repo_targets: usize,
  /// Distinct remote roots on the returned page (page-derived).
  #[serde(default, skip_serializing_if = "is_zero")]
  pub cross_repo_roots: usize,
  /// `http_call` client nodes on the page.
  #[serde(default, skip_serializing_if = "is_zero")]
  pub http_calls: usize,
  /// What this seed kind cannot prove, in plain language. Present only when the
  /// change set contains a seed that the extractors cover partially (module-only
  /// files, router configs, app-level middleware).
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub blind_spots: Vec<String>,
}

impl ImpactSummary {
  pub fn add(&mut self, other: &ImpactSummary) {
    self.files += other.files;
    self.files_matched += other.files_matched;
    self.files_unmatched += other.files_unmatched;
    self.changed_nodes += other.changed_nodes;
    self.seeds += other.seeds;
    self.affected_nodes += other.affected_nodes;
    self.routes += other.routes;
    self.gql += other.gql;
    self.tables += other.tables;
    self.columns += other.columns;
    self.collections += other.collections;
    self.ch_tables += other.ch_tables;
    self.ch_columns += other.ch_columns;
    self.env += other.env;
    self.topics += other.topics;
    self.queues += other.queues;
    self.exchanges += other.exchanges;
    self.components += other.components;
    self.hooks += other.hooks;
    self.functions += other.functions;
    self.other += other.other;
    self.partial |= other.partial;
    self.omitted_by_limit += other.omitted_by_limit;
    self.severity_counts.critical += other.severity_counts.critical;
    self.severity_counts.high += other.severity_counts.high;
    self.severity_counts.medium += other.severity_counts.medium;
    self.severity_counts.low += other.severity_counts.low;
    // `worst_severity` and the confidence statistics are page-derived and are
    // recomputed by `recount_targets` after the merged page is truncated.
    self.test_targets_excluded += other.test_targets_excluded;
    self.cross_repo_targets += other.cross_repo_targets;
    self.cross_repo_roots += other.cross_repo_roots;
    self.http_calls += other.http_calls;
    for spot in &other.blind_spots {
      if !self.blind_spots.contains(spot) {
        self.blind_spots.push(spot.clone());
      }
    }
  }

  /// Zero the page-derived counters (`affected_nodes` + per-kind + severity +
  /// confidence). Used after a merged multi-graph page is truncated, so
  /// `summary` describes the page that is actually returned. `test_targets_excluded`,
  /// `omitted_by_limit`, `files*` and `partial` are intentionally untouched.
  pub(crate) fn reset_target_counts(&mut self) {
    self.affected_nodes = 0;
    self.routes = 0;
    self.gql = 0;
    self.tables = 0;
    self.columns = 0;
    self.collections = 0;
    self.ch_tables = 0;
    self.ch_columns = 0;
    self.env = 0;
    self.topics = 0;
    self.queues = 0;
    self.exchanges = 0;
    self.components = 0;
    self.hooks = 0;
    self.functions = 0;
    self.other = 0;
    self.severity_counts = SeverityCounts::default();
    self.worst_severity = None;
    self.min_confidence = None;
    self.median_confidence = None;
    self.low_confidence_edges = 0;
    self.confidence_samples = 0;
    self.cross_repo_targets = 0;
    self.cross_repo_roots = 0;
    self.http_calls = 0;
  }

  /// Recompute every page-derived signal from `targets`: kind counters,
  /// severity counts, worst severity and confidence statistics.
  pub(crate) fn recount_targets(&mut self, targets: &[ImpactTarget]) {
    self.reset_target_counts();
    for target in targets {
      self.count_target(&target.node.kind);
      self.severity_counts.add(target.severity);
      self.worst_severity = Some(match self.worst_severity {
        Some(current) => current.max(target.severity),
        None => target.severity,
      });
    }
    let mut values: Vec<f32> = targets
      .iter()
      .filter_map(|target| target.confidence)
      .collect();
    values.sort_by(f32::total_cmp);
    self.confidence_samples = values.len();
    self.min_confidence = values.first().copied();
    self.median_confidence = median(&values);
    self.low_confidence_edges = targets
      .iter()
      .filter(|target| {
        target
          .confidence
          .is_some_and(|confidence| confidence < LOW_CONFIDENCE_THRESHOLD)
      })
      .count();
    self.cross_repo_targets = targets.iter().filter(|target| target.cross_repo).count();
    self.cross_repo_roots = targets
      .iter()
      .filter(|target| target.cross_repo)
      .filter_map(|target| target.node.root.as_deref())
      .collect::<HashSet<&str>>()
      .len();
    self.http_calls = targets
      .iter()
      .filter(|target| target.node.kind == "http_call")
      .count();
  }

  pub(crate) fn count_target(&mut self, kind: &str) {
    self.affected_nodes += 1;
    match kind {
      "route" => self.routes += 1,
      "gql" => self.gql += 1,
      "table" => self.tables += 1,
      "column" => self.columns += 1,
      "collection" => self.collections += 1,
      "ch_table" => self.ch_tables += 1,
      "ch_column" => self.ch_columns += 1,
      "env" => self.env += 1,
      "topic" => self.topics += 1,
      "queue" => self.queues += 1,
      "exchange" => self.exchanges += 1,
      "component" => self.components += 1,
      "hook" => self.hooks += 1,
      "http_call" => self.http_calls += 1,
      "fn" | "class" | "mod" => self.functions += 1,
      _ => self.other += 1,
    }
  }
}

/// Median of sorted values, rounded to 3 decimals for a stable JSON contract.
fn median(sorted: &[f32]) -> Option<f32> {
  let len = sorted.len();
  if len == 0 {
    return None;
  }
  let middle = if len % 2 == 1 {
    sorted[len / 2]
  } else {
    (sorted[len / 2 - 1] + sorted[len / 2]) / 2.0
  };
  Some((middle * 1000.0).round() / 1000.0)
}

/// One self-contained row of the top-N "what to check first" list.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImpactChecklistItem {
  /// 1-based rank on the returned page.
  pub rank: usize,
  pub node: NodeRef,
  pub severity: ImpactSeverity,
  pub distance: usize,
  pub direction: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub relation: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub confidence: Option<f32>,
  /// Same `[seed, …, parent]` chain as `ImpactTarget::via`.
  pub via: Vec<String>,
  /// Reached through a workspace link.
  #[serde(default, skip_serializing_if = "is_false")]
  pub cross_repo: bool,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub via_links: Vec<CrossLinkRef>,
  /// One-line reason, e.g. `route dependent at distance 1 via HANDLES from fn:src/users.ts#createUser`.
  pub why: String,
}

/// `why` for one target: kind/direction/distance/relation/where it came from,
/// plus a note when the chain is weak.
fn target_why(target: &ImpactTarget) -> String {
  let relation = target.relation.as_deref().unwrap_or("edge");
  let source = target
    .via
    .last()
    .cloned()
    .unwrap_or_else(|| "changed file".to_owned());
  let mut why = format!(
    "{} {} at distance {} via {} from {}",
    target.node.kind, target.direction, target.distance, relation, source
  );
  if let Some(confidence) = target.confidence {
    if confidence < LOW_CONFIDENCE_THRESHOLD {
      why.push_str(&format!(
        "; weakest edge {confidence:.2} < {LOW_CONFIDENCE_THRESHOLD}"
      ));
    }
  }
  if let Some(link) = target.via_links.last() {
    why.push_str(&format!(
      "; via workspace {} {} ({:.2}) from {}",
      link.kind,
      link.id,
      link.confidence,
      link
        .from_repo
        .as_deref()
        .or(Some(link.from_root.as_str()))
        .unwrap_or("other repo")
    ));
  }
  why
}

/// Top-`n` prefix of the already ranked page, each row self-contained.
pub(crate) fn build_checklist(targets: &[ImpactTarget], n: usize) -> Vec<ImpactChecklistItem> {
  targets
    .iter()
    .take(n)
    .enumerate()
    .map(|(index, target)| ImpactChecklistItem {
      rank: index + 1,
      node: target.node.clone(),
      severity: target.severity,
      distance: target.distance,
      direction: target.direction.clone(),
      relation: target.relation.clone(),
      confidence: target.confidence,
      via: target.via.clone(),
      cross_repo: target.cross_repo,
      via_links: target.via_links.clone(),
      why: target_why(target),
    })
    .collect()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImpactUnlinked {
  pub id: String,
  pub kind: String,
  /// `no_edges` | `no_handler` | `no_resolver` | `no_reads_writes` | `no_reads`
  /// | `no_publishes_consumes` | `no_data`
  pub reason_kind: String,
  pub reason: String,
  /// Absolute repo root; set when more than one graph is loaded.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub root: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImpactResponse {
  pub query: ImpactQuery,
  /// Seed nodes of the changed files — the traversal starts.
  pub changed: Vec<NodeRef>,
  pub affected: Vec<ImpactTarget>,
  /// Self-contained top-N of `affected` (ranked prefix); `affected` is not truncated.
  pub checklist: Vec<ImpactChecklistItem>,
  /// Resolution of every input.
  pub files: Vec<ImpactFile>,
  pub unmatched_files: Vec<String>,
  /// Test files dropped from seeds because `include_tests` is false.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub excluded_test_files: Vec<String>,
  /// Paths that resolved in more than one workspace repo (no `--repo`).
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub ambiguous_repo_files: Vec<String>,
  pub unlinked: Vec<ImpactUnlinked>,
  pub summary: ImpactSummary,
  pub advisory: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub next_step: Option<String>,
  /// Contract tag for CI consumers.
  pub schema: String,
  /// Workspace mode only; absent for single-repo / `--config` impact.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub workspace: Option<WorkspaceImpactInfo>,
}

/// Impact for the changed `query.files`. See the module docs for the two passes.
pub fn impact_with_memory(
  store: &GraphStore,
  memory: &MemoryGraph,
  query: &ImpactQuery,
) -> Result<ImpactResponse> {
  if query.depth > MAX_NEIGHBORS_DEPTH {
    bail!(
      "depth {} exceeds maximum {MAX_NEIGHBORS_DEPTH}",
      query.depth
    );
  }
  if query.limit == 0 || query.limit > MAX_IMPACT_LIMIT {
    bail!("limit {} is outside 1..={MAX_IMPACT_LIMIT}", query.limit);
  }

  let (mut resolved, unmatched_files) = resolve_files(store, query)?;

  let mut excluded_test_files: Vec<String> = Vec::new();
  let mut seeds: Vec<Node> = Vec::new();
  let mut seen_seeds: HashSet<String> = HashSet::new();
  let mut used_fallback = false;
  let mut seeds_truncated = false;

  for entry in &mut resolved {
    let Some(path) = entry.file.path.clone() else {
      continue;
    };
    if !query.include_tests && is_test_source_path(Some(path.as_str())) {
      entry.file.matched_by = "test_excluded".to_owned();
      excluded_test_files.push(path);
      continue;
    }
    let (file_seeds, fallback, truncated) = select_seeds(&entry.nodes);
    used_fallback |= fallback;
    seeds_truncated |= truncated;
    for seed in file_seeds {
      if seen_seeds.insert(seed.id.clone()) {
        seeds.push(seed);
      }
    }
  }
  excluded_test_files.sort();
  excluded_test_files.dedup();
  // Global order: `changed[]` must not depend on the order the files were passed in.
  sort_seeds(&mut seeds);
  let files: Vec<ImpactFile> = resolved.into_iter().map(|entry| entry.file).collect();

  let walk = run_impact_walk(store, memory, query, &seeds)?;
  let mut targets = walk.targets;
  sort_targets(&mut targets);

  // Everything the walk found that the page cannot carry: safety-cap drops
  // (pathological graphs only) plus the severity-first `--limit` truncation.
  // `affected.len() + omitted_by_limit` is the discovered candidate count.
  let omitted_by_limit = walk
    .omitted
    .saturating_add(targets.len().saturating_sub(query.limit));
  let limit_truncated = targets.len() > query.limit;
  targets.truncate(query.limit);

  let mut summary = ImpactSummary {
    files: files.len(),
    files_matched: files.iter().filter(|file| file.path.is_some()).count(),
    changed_nodes: seeds.len(),
    seeds: seeds.len(),
    omitted_by_limit,
    test_targets_excluded: walk.test_targets_excluded,
    ..ImpactSummary::default()
  };
  summary.files_unmatched = summary.files.saturating_sub(summary.files_matched);
  summary.recount_targets(&targets);
  summary.blind_spots = blind_spots(store, &seeds, used_fallback)?;
  let checklist = build_checklist(&targets, DEFAULT_CHECKLIST_LIMIT);
  let affected = targets;
  let unlinked = walk.unlinked;

  let partial = walk.partial
    || limit_truncated
    || !unmatched_files.is_empty()
    || !excluded_test_files.is_empty()
    || seeds_truncated;
  summary.partial = partial;

  let next_step = next_step(
    query,
    &files,
    &unmatched_files,
    &excluded_test_files,
    &affected,
    seeds.is_empty(),
    omitted_by_limit,
    seeds_truncated,
    used_fallback,
  );

  Ok(ImpactResponse {
    query: query.clone(),
    changed: seeds.into_iter().map(node_ref).collect(),
    affected,
    checklist,
    files,
    unmatched_files,
    excluded_test_files,
    ambiguous_repo_files: Vec::new(),
    unlinked,
    summary,
    advisory: IMPACT_ADVISORY.to_owned(),
    next_step,
    schema: IMPACT_SCHEMA.to_owned(),
    workspace: None,
  })
}

/// One impact walk from explicit seed nodes. Shared by the single-graph path
/// and the cross-repo phase, which seeds peer nodes reached through a link.
pub(crate) struct ImpactWalk {
  pub targets: Vec<ImpactTarget>,
  pub unlinked: Vec<ImpactUnlinked>,
  pub test_targets_excluded: usize,
  pub partial: bool,
  pub omitted: usize,
}

pub(crate) fn run_impact_walk(
  store: &GraphStore,
  memory: &MemoryGraph,
  query: &ImpactQuery,
  seeds: &[Node],
) -> Result<ImpactWalk> {
  let seed_ids: Vec<String> = seeds.iter().map(|seed| seed.id.clone()).collect();
  let seed_set: HashSet<String> = seed_ids.iter().cloned().collect();
  // Traversal capacity is independent of `--limit`: the page is a later
  // severity-first truncation, so a low d1 node can never crowd out a high d3
  // target. The cap is a safety bound only; seed slots are added on top.
  let walk_budget = seed_ids.len().saturating_add(MAX_IMPACT_CANDIDATES);
  // A seed consumes one slot of its own walk; the effects pass is per seed.
  let effect_budget = MAX_IMPACT_CANDIDATES.saturating_add(1);

  let incoming = memory.blast_radius_many(&seed_ids, query.depth, None, walk_budget)?;
  let mut merged: HashMap<String, MergeEntry> = HashMap::new();
  let mut linked: HashSet<String> = HashSet::new();
  for hop in incoming.hops.values() {
    if let Some(parent) = &hop.parent {
      if seed_set.contains(parent) {
        linked.insert(parent.clone());
      }
    }
  }
  merge_walk(&mut merged, &incoming, "dependent", None, memory);

  let mut effect_partial = false;
  let mut effect_omitted = 0usize;
  for seed in seeds {
    let Some((kinds, effect_depth)) = effect_plan(&seed.kind, query.depth) else {
      continue;
    };
    let allowed: HashSet<String> = kinds.iter().map(|kind| (*kind).to_owned()).collect();
    let walk = memory.effects(&seed.id, effect_depth, &allowed, effect_budget)?;
    effect_partial |= walk.partial;
    effect_omitted += walk.omitted;
    if walk.hits.len() > 1 {
      linked.insert(seed.id.clone());
    }
    let ui_only = matches!(seed.kind.as_str(), "component" | "hook");
    merge_walk(
      &mut merged,
      &walk,
      "effect",
      ui_only.then_some(UI_TARGETS),
      memory,
    );
  }

  for id in &seed_ids {
    merged.remove(id);
  }

  // Hidden test targets are counted before `limit` so the number is honest about
  // what the default filter removed, not just about the returned page.
  let test_targets_excluded = if query.include_tests {
    0
  } else {
    merged
      .keys()
      .filter(|id| {
        memory.node(id).is_some_and(|node| {
          !NOISE_KINDS.contains(&node.kind.as_str()) && is_test_source_path(node.path.as_deref())
        })
      })
      .count()
  };

  let targets: Vec<ImpactTarget> = merged
    .into_iter()
    .filter(|(id, _)| is_reportable(id, query.include_tests, memory))
    .filter_map(|(id, entry)| {
      let node = memory.node(&id)?;
      let severity = severity_for(
        entry.distance,
        &node.kind,
        entry.direction,
        entry.via_kinds.last().map(String::as_str),
        entry.confidence,
        &entry.via_kinds,
        node.path.as_deref(),
      );
      Some(ImpactTarget {
        node: node_ref(node.clone()),
        distance: entry.distance,
        relation: entry.via_kinds.last().cloned(),
        via: entry.via,
        via_kinds: entry.via_kinds,
        severity,
        confidence: entry.confidence,
        direction: entry.direction.to_owned(),
        root: None,
        cross_repo: false,
        link_kind: None,
        link_confidence: None,
        via_links: Vec::new(),
      })
    })
    .collect();

  let mut unlinked: Vec<ImpactUnlinked> = Vec::new();
  for seed in seeds {
    if linked.contains(&seed.id) {
      continue;
    }
    if let Some(entry) = seed_unlinked(store, &seed.id, &seed.kind)? {
      unlinked.push(entry);
    }
  }

  Ok(ImpactWalk {
    targets,
    unlinked,
    test_targets_excluded,
    partial: incoming.partial || effect_partial,
    omitted: incoming.omitted.saturating_add(effect_omitted),
  })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn next_step(
  query: &ImpactQuery,
  files: &[ImpactFile],
  unmatched: &[String],
  excluded_test_files: &[String],
  affected: &[ImpactTarget],
  no_seeds: bool,
  omitted_by_limit: usize,
  seeds_truncated: bool,
  used_fallback: bool,
) -> Option<String> {
  if query.files.is_empty() {
    return Some(
      "Pass the changed paths with --files, or pipe a diff with --stdin, --since, --staged, or --working-tree."
        .to_owned(),
    );
  }
  if !unmatched.is_empty() {
    if files.iter().any(|file| file.matched_by == "ambiguous") {
      return Some(
        "A changed path matches more than one file in the graph; pass the full path from the repository root."
          .to_owned(),
      );
    }
    if files.iter().any(|file| file.matched_by == "directory") {
      return Some(
        "Directories are not expanded; pass the changed files inside them (or pipe git diff --name-only)."
          .to_owned(),
      );
    }
    return Some(format!(
      "{} changed path(s) have no nodes in the graph (not indexed, or deleted?); run ctxspan index and retry. These paths are listed in unmatched_files.",
      unmatched.len()
    ));
  }
  if !affected.is_empty() {
    let mut notes: Vec<String> = Vec::new();
    if omitted_by_limit > 0 {
      notes.push(format!(
        "{omitted_by_limit} node(s) omitted by --limit; raise --limit or narrow the file list."
      ));
    }
    if !excluded_test_files.is_empty() {
      notes.push(format!(
        "{} test file(s) skipped; pass --include-tests to include them.",
        excluded_test_files.len()
      ));
    }
    if seeds_truncated {
      notes.push(format!(
        "seed list truncated at {MAX_SEEDS_PER_FILE} per file; split the change set."
      ));
    }
    if used_fallback {
      notes.push("Some seeds are module nodes, not symbols.".to_owned());
    }
    return (!notes.is_empty()).then(|| notes.join(" "));
  }
  if no_seeds {
    if !excluded_test_files.is_empty() {
      return Some(
        "The changed paths are test files only and were skipped; pass --include-tests to include them."
          .to_owned(),
      );
    }
    return Some(
      "No seed nodes were selected from the changed paths; an empty report is not proof that nothing is affected."
        .to_owned(),
    );
  }
  Some(
    "No static edges were extracted from these seeds; an empty affected list is not proof that nothing is affected. Use references or explain to inspect single symbols."
      .to_owned(),
  )
}

// ---------------------------------------------------------------------------
// Path resolution
// ---------------------------------------------------------------------------

enum Stage {
  Exact { path: String, nodes: Vec<Node> },
  Pending(Vec<String>),
  Unresolved,
}

struct ResolvedFile {
  file: ImpactFile,
  nodes: Vec<Node>,
}

fn resolve_files(
  store: &GraphStore,
  query: &ImpactQuery,
) -> Result<(Vec<ResolvedFile>, Vec<String>)> {
  let mut stages: Vec<(String, Stage)> = Vec::new();
  let mut seen_inputs: HashSet<&str> = HashSet::new();

  for input in &query.files {
    if !seen_inputs.insert(input.as_str()) {
      continue;
    }
    let normalized = normalize_path(input);
    if normalized.is_empty() {
      stages.push((input.clone(), Stage::Unresolved));
      continue;
    }
    let candidates = path_candidates(&normalized, query.base_dir.as_deref());
    let mut exact: Option<(String, Vec<Node>)> = None;
    for candidate in &candidates {
      let nodes = store.nodes_with_paths(std::slice::from_ref(candidate))?;
      if !nodes.is_empty() {
        exact = Some((candidate.clone(), nodes));
        break;
      }
    }
    match exact {
      Some((path, nodes)) => stages.push((input.clone(), Stage::Exact { path, nodes })),
      None => stages.push((input.clone(), Stage::Pending(candidates))),
    }
  }

  let needs_all_nodes = stages
    .iter()
    .any(|(_, stage)| matches!(stage, Stage::Pending(_)));
  let by_path = if needs_all_nodes {
    let mut map: HashMap<String, Vec<Node>> = HashMap::new();
    for node in store.all_nodes()? {
      if let Some(path) = node.path.clone() {
        map.entry(path).or_default().push(node);
      }
    }
    map
  } else {
    HashMap::new()
  };

  let mut resolved: Vec<ResolvedFile> = Vec::new();
  let mut unmatched: Vec<String> = Vec::new();

  for (input, stage) in stages {
    match stage {
      Stage::Exact { path, nodes } => resolved.push(ResolvedFile {
        file: ImpactFile {
          input,
          path: Some(path),
          matched_by: "exact".to_owned(),
          nodes: nodes.len(),
          root: None,
        },
        nodes,
      }),
      Stage::Pending(candidates) => {
        let mut matched: Option<(String, String)> = None;
        for candidate in &candidates {
          let mut hits: Vec<&String> = by_path
            .keys()
            .filter(|path| suffix_matches(path, candidate))
            .collect();
          hits.sort();
          hits.dedup();
          match hits.len() {
            0 => continue,
            1 => {
              matched = Some((hits[0].clone(), "suffix".to_owned()));
              break;
            }
            _ => {
              matched = Some((String::new(), "ambiguous".to_owned()));
              break;
            }
          }
        }
        match matched {
          Some((path, matched_by)) if matched_by != "ambiguous" => {
            let nodes = by_path.get(&path).cloned().unwrap_or_default();
            resolved.push(ResolvedFile {
              file: ImpactFile {
                input,
                path: Some(path),
                matched_by,
                nodes: nodes.len(),
                root: None,
              },
              nodes,
            });
          }
          Some((_, matched_by)) => {
            resolved.push(ResolvedFile {
              file: ImpactFile {
                input: input.clone(),
                path: None,
                matched_by,
                nodes: 0,
                root: None,
              },
              nodes: Vec::new(),
            });
            unmatched.push(input);
          }
          None => {
            let directory = is_directory(&input, query.base_dir.as_deref());
            resolved.push(ResolvedFile {
              file: ImpactFile {
                input: input.clone(),
                path: None,
                matched_by: if directory { "directory" } else { "none" }.to_owned(),
                nodes: 0,
                root: None,
              },
              nodes: Vec::new(),
            });
            unmatched.push(input);
          }
        }
      }
      Stage::Unresolved => {
        resolved.push(ResolvedFile {
          file: ImpactFile {
            input: input.clone(),
            path: None,
            matched_by: "none".to_owned(),
            nodes: 0,
            root: None,
          },
          nodes: Vec::new(),
        });
        unmatched.push(input);
      }
    }
  }

  unmatched.sort();
  unmatched.dedup();
  // Keep the caller's order: `files[]` and `unmatched_files` are both stable.
  let order: Vec<&str> = query.files.iter().map(String::as_str).collect();
  unmatched.sort_by_key(|input| {
    order
      .iter()
      .position(|seen| seen == input)
      .unwrap_or(usize::MAX)
  });

  Ok((resolved, unmatched))
}

fn is_directory(input: &str, base_dir: Option<&str>) -> bool {
  if Path::new(input).is_dir() {
    return true;
  }
  match base_dir {
    Some(base) => Path::new(base).join(input).is_dir(),
    None => false,
  }
}

/// `\` → `/`, collapse `//`, drop leading `./`, trailing `/`, and fold `a/../b`
/// lexically (no filesystem access).
fn normalize_path(input: &str) -> String {
  let mut text = input.trim().replace('\\', "/");
  while text.contains("//") {
    text = text.replace("//", "/");
  }
  while let Some(rest) = text.strip_prefix("./") {
    text = rest.to_owned();
  }
  if text.len() > 1 && text.ends_with('/') {
    text.pop();
  }
  let absolute = text.starts_with('/');
  let mut parts: Vec<&str> = Vec::new();
  for part in text.split('/') {
    match part {
      "" | "." => {}
      ".." => match parts.last() {
        Some(last) if *last != ".." => {
          parts.pop();
        }
        _ => {
          if !absolute {
            parts.push("..");
          }
        }
      },
      other => parts.push(other),
    }
  }
  let mut joined = parts.join("/");
  if absolute {
    joined.insert(0, '/');
  }
  joined
}

fn path_candidates(normalized: &str, base_dir: Option<&str>) -> Vec<String> {
  let mut out = vec![normalized.to_owned()];
  if Path::new(normalized).is_absolute() {
    if let Ok(canonical) = fs::canonicalize(normalized) {
      let canonical = normalize_path(&canonical.to_string_lossy());
      if !canonical.is_empty() && !out.contains(&canonical) {
        out.push(canonical);
      }
    }
    return out;
  }
  if let Some(base) = base_dir {
    let base = normalize_path(base);
    if !base.is_empty() {
      let joined = normalize_path(&format!("{base}/{normalized}"));
      if !out.contains(&joined) {
        out.push(joined);
      }
    }
  }
  out
}

fn suffix_matches(path: &str, candidate: &str) -> bool {
  path == candidate
    || candidate.ends_with(&format!("/{path}"))
    || path.ends_with(&format!("/{candidate}"))
}

// ---------------------------------------------------------------------------
// Seed selection and effect plan
// ---------------------------------------------------------------------------

fn select_seeds(nodes: &[Node]) -> (Vec<Node>, bool, bool) {
  let mut seeds: Vec<Node> = nodes
    .iter()
    .filter(|node| SEED_KINDS.contains(&node.kind.as_str()))
    .cloned()
    .collect();
  let mut fallback = false;
  if seeds.is_empty() {
    // A file without extracted symbols still has a module node, and that node
    // carries the import edges. Prefer it over the dead `file:` node so that a
    // config/constant/anonymous-middleware change reaches its importers instead
    // of reporting "0 affected".
    seeds = nodes
      .iter()
      .filter(|node| node.kind == "mod")
      .cloned()
      .collect();
    if seeds.is_empty() {
      seeds = nodes
        .iter()
        .filter(|node| node.kind == "file")
        .cloned()
        .collect();
    }
    fallback = !seeds.is_empty();
  } else if let Some(module) = nodes.iter().find(|node| node.kind == "mod") {
    // Symbols answer "who calls this function", but a file change also affects
    // every module that imports it. Without the module seed `src/App/const.ts`
    // (a constants file with one helper) reported 0 affected and 85 importers
    // were invisible. IMPORTS-only paths are ranked Low, so this does not bury
    // the real route/data impact.
    seeds.push(module.clone());
  }
  seeds.sort_by(seed_order);
  seeds.dedup_by(|a, b| a.id == b.id);
  let truncated = seeds.len() > MAX_SEEDS_PER_FILE;
  seeds.truncate(MAX_SEEDS_PER_FILE);
  (seeds, fallback, truncated)
}

fn path_key(node: &Node) -> &str {
  node.path.as_deref().unwrap_or("")
}

fn seed_order(a: &Node, b: &Node) -> std::cmp::Ordering {
  (path_key(a), a.line.unwrap_or(0), a.id.as_str()).cmp(&(
    path_key(b),
    b.line.unwrap_or(0),
    b.id.as_str(),
  ))
}

/// Seed order is global: `(path, line, id)` across every changed file, so
/// `changed[]` does not depend on the order the files were passed in.
fn sort_seeds(seeds: &mut [Node]) {
  seeds.sort_by(seed_order);
}

const UI_TARGETS: &[&str] = &["route", "gql"];

/// Outgoing edges this seed may follow, and how far.
///
/// `CALLS` is deliberately absent for `fn`: "who I call" is not "what is
/// affected", and any util would pull in half the repository. UI nodes only
/// follow `CALLS` into `route`/`gql` — the same UI → API edge `route_to_data` uses.
fn effect_plan(kind: &str, depth: usize) -> Option<(Vec<&'static str>, usize)> {
  match kind {
    "route" => Some((
      vec!["HANDLES", "READS", "WRITES", "PUBLISHES", "CONSUMES"],
      depth.min(2),
    )),
    "ui_route" => Some((vec!["RENDERS"], depth.min(2))),
    "gql" => Some((
      vec!["RESOLVES", "READS", "WRITES", "PUBLISHES", "CONSUMES"],
      depth.min(2),
    )),
    "fn" | "class" | "struct" | "impl" | "trait" => Some((
      vec!["READS", "WRITES", "PUBLISHES", "CONSUMES"],
      depth.min(1),
    )),
    "component" | "hook" => Some((vec!["CALLS"], depth.min(1))),
    _ => None,
  }
}

// ---------------------------------------------------------------------------
// Merge and rank
// ---------------------------------------------------------------------------

struct MergeEntry {
  distance: usize,
  via: Vec<String>,
  via_kinds: Vec<String>,
  confidence: Option<f32>,
  direction: &'static str,
}

impl MergeEntry {
  /// Strict ordering over one target's candidate paths: closer wins; at equal
  /// distance a `dependent` (incoming) edge beats an `effect`; then the stronger
  /// min-along-path confidence. Ties keep the first entry (seeds are walked in a
  /// stable order), so the result does not depend on insertion accidents.
  fn is_better_than(&self, other: &MergeEntry) -> bool {
    match self.distance.cmp(&other.distance) {
      Ordering::Less => return true,
      Ordering::Greater => return false,
      Ordering::Equal => {}
    }
    match direction_rank(self.direction).cmp(&direction_rank(other.direction)) {
      Ordering::Less => return true,
      Ordering::Greater => return false,
      Ordering::Equal => {}
    }
    confidence_key(self) > confidence_key(other)
  }
}

fn direction_rank(direction: &str) -> u8 {
  if direction == "dependent" {
    0
  } else {
    1
  }
}

fn confidence_key(entry: &MergeEntry) -> f32 {
  entry.confidence.unwrap_or(0.0)
}

fn merge_walk(
  merged: &mut HashMap<String, MergeEntry>,
  walk: &MultiWalk,
  direction: &'static str,
  kind_filter: Option<&[&str]>,
  memory: &MemoryGraph,
) {
  for hit in &walk.hits {
    if let Some(kinds) = kind_filter {
      let Some(node) = memory.node(&hit.id) else {
        continue;
      };
      if !kinds.contains(&node.kind.as_str()) {
        continue;
      }
    }
    let (via, via_kinds, confidence) = chain_of(walk, hit);
    let candidate = MergeEntry {
      distance: hit.distance,
      via,
      via_kinds,
      confidence,
      direction,
    };
    match merged.get(&hit.id) {
      // Replace only when the new path is strictly better; equal candidates keep the first.
      Some(existing) if !candidate.is_better_than(existing) => {}
      _ => {
        merged.insert(hit.id.clone(), candidate);
      }
    }
  }
}

/// `via` = `[seed, …, parent]`; `via_kinds[i]` is the kind of that hop.
fn chain_of(walk: &MultiWalk, hit: &WalkHit) -> (Vec<String>, Vec<String>, Option<f32>) {
  let mut via = Vec::new();
  let mut via_kinds = Vec::new();
  let mut confidence: Option<f32> = None;
  let mut current = hit.id.clone();
  let mut guard = 0usize;
  while let Some(hop) = walk.hops.get(&current) {
    let Some(parent) = &hop.parent else {
      break;
    };
    via.push(parent.clone());
    if let Some(kind) = &hop.edge_kind {
      via_kinds.push(kind.clone());
    }
    if let Some(value) = hop.confidence {
      confidence = Some(match confidence {
        Some(current_min) => current_min.min(value),
        None => value,
      });
    }
    current = parent.clone();
    guard += 1;
    if guard > MAX_NEIGHBORS_DEPTH {
      break;
    }
  }
  via.reverse();
  via_kinds.reverse();
  (via, via_kinds, confidence)
}

fn is_reportable(id: &str, include_tests: bool, memory: &MemoryGraph) -> bool {
  let Some(node) = memory.node(id) else {
    return false;
  };
  if !include_tests && is_test_source_path(node.path.as_deref()) {
    return false;
  }
  !NOISE_KINDS.contains(&node.kind.as_str())
}

/// Deterministic page order: `severity desc → distance asc → kind priority →
/// confidence desc → id → root`. Severity first, so `--limit` keeps the loudest
/// targets. Shared with `MultiGraph::impact`, which re-sorts after merging graphs.
pub(crate) fn sort_targets(targets: &mut [ImpactTarget]) {
  targets.sort_by(|a, b| {
    b.severity
      .cmp(&a.severity)
      .then_with(|| a.distance.cmp(&b.distance))
      .then_with(|| kind_priority(&a.node.kind).cmp(&kind_priority(&b.node.kind)))
      .then_with(|| {
        b.confidence
          .unwrap_or(0.0)
          .total_cmp(&a.confidence.unwrap_or(0.0))
      })
      .then_with(|| a.node.id.cmp(&b.node.id))
      .then_with(|| a.node.root.cmp(&b.node.root))
  });
}

fn kind_priority(kind: &str) -> u8 {
  match kind {
    "route" | "gql" => 0,
    "table" | "column" | "collection" | "ch_table" | "ch_column" | "ch_mv" | "mongo_field" => 1,
    "env" | "topic" | "queue" | "exchange" | "binding" | "http_call" => 2,
    "component" | "hook" | "ui_route" => 3,
    "fn" | "class" | "mod" | "struct" | "impl" | "trait" | "enum" | "const" => 4,
    _ => 5,
  }
}

/// Severity classes, reusing the `kind_priority` buckets so a new kind cannot be
/// classified in one place and forgotten in the other.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SeverityClass {
  Endpoint,
  Ui,
  Structural,
  Other,
}

fn severity_class(kind: &str) -> SeverityClass {
  match kind_priority(kind) {
    0..=2 => SeverityClass::Endpoint,
    3 => SeverityClass::Ui,
    4 => SeverityClass::Structural,
    _ => SeverityClass::Other,
  }
}

/// Base severity by class, direction and distance.
fn base_severity(distance: usize, class: SeverityClass, direction: &str) -> ImpactSeverity {
  use ImpactSeverity::{Critical, High, Low, Medium};
  match class {
    SeverityClass::Endpoint => {
      if direction == "effect" {
        match distance {
          0..=1 => Critical,
          2 => High,
          3 => Medium,
          _ => Low,
        }
      } else {
        match distance {
          0..=2 => Critical,
          3 => High,
          _ => Medium,
        }
      }
    }
    SeverityClass::Ui => {
      if direction == "effect" {
        match distance {
          0..=1 => Medium,
          _ => Low,
        }
      } else {
        match distance {
          0..=2 => High,
          3 => Medium,
          _ => Low,
        }
      }
    }
    SeverityClass::Structural => {
      if distance <= 2 {
        Medium
      } else {
        Low
      }
    }
    SeverityClass::Other => Low,
  }
}

/// Severity of one target (P-06 policy). Steps only ever lower the level:
///
/// 1. base by class / direction / distance;
/// 2. read effects (`READS`/`CONSUMES`) one level quieter than write effects;
/// 3. import-only chains are `low` ("who imports the file" is not critical);
/// 4. test paths are `low` (only reachable with `--include-tests`);
/// 5. chain confidence `< LOW_CONFIDENCE_THRESHOLD` loses one level.
#[allow(clippy::too_many_arguments)]
pub(crate) fn severity_for(
  distance: usize,
  kind: &str,
  direction: &str,
  relation: Option<&str>,
  confidence: Option<f32>,
  via_kinds: &[String],
  path: Option<&str>,
) -> ImpactSeverity {
  let mut severity = base_severity(distance, severity_class(kind), direction);

  if direction == "effect" && matches!(relation, Some("READS" | "CONSUMES")) {
    severity = severity.downgrade();
  }

  if !via_kinds.is_empty() && via_kinds.iter().all(|kind| kind == "IMPORTS") {
    severity = ImpactSeverity::Low;
  }

  if is_test_source_path(path) {
    severity = ImpactSeverity::Low;
  }

  if let Some(confidence) = confidence {
    if confidence < LOW_CONFIDENCE_THRESHOLD {
      severity = severity.downgrade();
    }
  }

  severity
}

// ---------------------------------------------------------------------------
// Unlinked seeds
// ---------------------------------------------------------------------------

/// Anything this seed set cannot prove. Kept short and free of ids: the caller
/// already has `changed[]` and `unlinked[]`.
fn blind_spots(store: &GraphStore, seeds: &[Node], used_fallback: bool) -> Result<Vec<String>> {
  let mut spots: Vec<String> = Vec::new();
  if used_fallback {
    spots.push(
      "This file has no extracted symbols: impact starts from its module node and follows static import/call edges only, so runtime registration (plugin arrays, string keys, config lookups) is invisible.".to_owned(),
    );
  }
  if seeds
    .iter()
    .any(|seed| seed.kind == "ui_route" || seed.id.starts_with("route:UI "))
  {
    spots.push(
      "UI routes come from the router config. RENDERS follows the configured page component; components mounted by a wrapper (permission gate, layout, suspense fallback) are not part of the chain.".to_owned(),
    );
  }
  let mut middleware = false;
  for seed in seeds.iter().filter(|seed| seed.kind == "fn") {
    // `app.use(fn)` is recorded as route → middleware CALLS. Order of
    // registration is not modelled, so the fan-out is an upper bound.
    if store
      .edges_in(&seed.id, "CALLS")?
      .iter()
      .any(|(_, caller)| caller.id.starts_with("route:"))
    {
      middleware = true;
      break;
    }
  }
  if middleware {
    spots.push(
      "App-level middleware is attached to every route behind the same app/router. Registration order is not modelled, so a route listed here may sit before the middleware in source.".to_owned(),
    );
  }
  Ok(spots)
}

fn seed_unlinked(store: &GraphStore, id: &str, kind: &str) -> Result<Option<ImpactUnlinked>> {
  let build = |reason_kind: &str, reason: String| ImpactUnlinked {
    id: id.to_owned(),
    kind: kind.to_owned(),
    reason_kind: reason_kind.to_owned(),
    reason,
    root: None,
  };
  if let Some((reason_kind, reason)) = unlinked_reason_kind(store, id)? {
    return Ok(Some(build(reason_kind, reason)));
  }
  if kind == "route" && store.edges_out(id, "HANDLES")?.is_empty() {
    return Ok(Some(build(
      "no_handler",
      "no HANDLES from this route. Dynamic and anonymous handlers are not in the graph.".to_owned(),
    )));
  }
  // Only the root operation needs RESOLVES; a nested field may reach data
  // directly (ADR-035), so it falls through to the data test.
  if kind == "gql"
    && crate::graph::is_root_gql_id(id)
    && store.edges_out(id, "RESOLVES")?.is_empty()
  {
    return Ok(Some(build(
      "no_resolver",
      "no RESOLVES from this operation.".to_owned(),
    )));
  }
  if !has_impact_edges(store, id)? {
    return Ok(Some(build(
      "no_edges",
      "no static edges were extracted for this symbol.".to_owned(),
    )));
  }
  Ok(None)
}

/// Any edge in either direction that `impact` could have walked.
fn has_impact_edges(store: &GraphStore, id: &str) -> Result<bool> {
  let kinds: HashSet<String> = default_blast_radius_kinds().into_iter().collect();
  let edges = store.incident_edges(id, &["DEFINES", "CONTAINS"])?;
  Ok(edges.iter().any(|edge| kinds.contains(&edge.edge.kind)))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::extractor::ExtractResult;
  use crate::graph::Edge;
  use std::path::PathBuf;
  use std::time::{SystemTime, UNIX_EPOCH};

  fn node(id: &str, kind: &str, path: &str, line: Option<u32>) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(id.rsplit([':', '#']).next().unwrap_or(id).to_owned()),
      path: Some(path.to_owned()),
      line,
    }
  }

  fn store_with(nodes: Vec<Node>, edges: Vec<Edge>) -> (GraphStore, MemoryGraph, PathBuf) {
    let path = std::env::temp_dir().join(format!(
      "ctxspan-impact-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_file(&path);
    let mut store = GraphStore::open(&path).unwrap();
    store
      .replace_all(&ExtractResult { nodes, edges }, "test")
      .unwrap();
    let memory = MemoryGraph::from_store(&store).unwrap();
    (store, memory, path)
  }

  fn fixture() -> (GraphStore, MemoryGraph, PathBuf) {
    store_with(
      vec![
        node("route:POST /api/users", "route", "src/app.ts", Some(7)),
        node("route:GET /api/users/:id", "route", "src/app.ts", Some(8)),
        node(
          "route:DELETE /api/users/:id",
          "route",
          "src/app.ts",
          Some(9),
        ),
        node("fn:src/app.ts#mount", "fn", "src/app.ts", Some(3)),
        node("fn:src/users.ts#createUser", "fn", "src/users.ts", Some(1)),
        node("fn:src/users.ts#getUser", "fn", "src/users.ts", Some(5)),
        node("fn:src/admin.ts#patchUser", "fn", "src/admin.ts", Some(1)),
        node(
          "route:PUT /api/admin/users",
          "route",
          "src/admin.ts",
          Some(4),
        ),
        node("gql:Query.users", "gql", "schema.graphql", Some(6)),
        node(
          "table:public.users",
          "table",
          "migrations/001_users.sql",
          Some(1),
        ),
        node(
          "column:public.users.user_id",
          "column",
          "migrations/001_users.sql",
          Some(2),
        ),
        node(
          "column:public.users.email",
          "column",
          "migrations/001_users.sql",
          Some(3),
        ),
        node(
          "migration:migrations/001_users.sql",
          "migration",
          "migrations/001_users.sql",
          Some(1),
        ),
        node(
          "component:src/RegisterForm.tsx#RegisterForm",
          "component",
          "src/RegisterForm.tsx",
          Some(4),
        ),
        node(
          "fn:src/users.spec.ts#testCreate",
          "fn",
          "src/users.spec.ts",
          Some(1),
        ),
        node("mod:src/app", "mod", "src/app.ts", None),
        node("fn:src/util.ts#orphan", "fn", "src/util.ts", Some(1)),
        node(
          "fn:src/config.ts#readConfig",
          "fn",
          "src/config.ts",
          Some(1),
        ),
        node("env:DATABASE_URL", "env", "src/config.ts", Some(1)),
        node("file:src/types.d.ts", "file", "src/types.d.ts", None),
        node("mod:src/types", "mod", "src/types.d.ts", None),
      ],
      vec![
        Edge::new(
          "route:POST /api/users",
          "fn:src/users.ts#createUser",
          "HANDLES",
          0.9,
        ),
        Edge::new(
          "route:GET /api/users/:id",
          "fn:src/users.ts#getUser",
          "HANDLES",
          0.85,
        ),
        Edge::new(
          "route:PUT /api/admin/users",
          "fn:src/admin.ts#patchUser",
          "HANDLES",
          0.9,
        ),
        Edge::new(
          "gql:Query.users",
          "fn:src/users.ts#getUser",
          "RESOLVES",
          0.9,
        ),
        Edge::new(
          "fn:src/users.ts#createUser",
          "table:public.users",
          "WRITES",
          0.9,
        ),
        Edge::new(
          "fn:src/users.ts#createUser",
          "column:public.users.user_id",
          "WRITES",
          0.9,
        ),
        Edge::new(
          "fn:src/users.ts#getUser",
          "table:public.users",
          "READS",
          0.8,
        ),
        Edge::new(
          "fn:src/users.ts#getUser",
          "column:public.users.user_id",
          "READS",
          0.8,
        ),
        Edge::new(
          "fn:src/admin.ts#patchUser",
          "column:public.users.user_id",
          "WRITES",
          0.85,
        ),
        Edge::new(
          "component:src/RegisterForm.tsx#RegisterForm",
          "route:POST /api/users",
          "CALLS",
          0.7,
        ),
        Edge::new(
          "fn:src/app.ts#mount",
          "fn:src/users.ts#createUser",
          "CALLS",
          0.9,
        ),
        Edge::new(
          "fn:src/users.spec.ts#testCreate",
          "fn:src/users.ts#createUser",
          "CALLS",
          0.9,
        ),
        Edge::new(
          "fn:src/config.ts#readConfig",
          "env:DATABASE_URL",
          "READS",
          0.9,
        ),
        Edge::new("mod:src/app", "fn:src/app.ts#mount", "DEFINES", 1.0),
      ],
    )
  }

  fn query(files: &[&str]) -> ImpactQuery {
    ImpactQuery {
      files: files.iter().map(|file| (*file).to_owned()).collect(),
      ..ImpactQuery::new(Vec::new())
    }
  }

  fn run(store: &GraphStore, memory: &MemoryGraph, query: &ImpactQuery) -> ImpactResponse {
    impact_with_memory(store, memory, query).unwrap()
  }

  fn target<'a>(response: &'a ImpactResponse, id: &str) -> Option<&'a ImpactTarget> {
    response.affected.iter().find(|item| item.node.id == id)
  }

  fn ids(response: &ImpactResponse) -> Vec<&str> {
    response
      .affected
      .iter()
      .map(|item| item.node.id.as_str())
      .collect()
  }

  #[test]
  fn normalizes_dot_slash_and_backslash_paths() {
    let (store, memory, path) = fixture();
    let response = run(
      &store,
      &memory,
      &query(&["./src/users.ts", "src\\users.ts", "src//users.ts"]),
    );
    assert_eq!(response.files.len(), 3);
    for file in &response.files {
      assert_eq!(file.path.as_deref(), Some("src/users.ts"), "{file:?}");
      assert_eq!(file.matched_by, "exact", "{file:?}");
      assert_eq!(file.nodes, 2);
    }
    assert!(response.unmatched_files.is_empty());
    let _ = fs::remove_file(path);
  }

  #[test]
  fn suffix_match_for_path_above_graph_root() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["fixtures/x/src/users.ts"]));
    assert_eq!(response.files[0].path.as_deref(), Some("src/users.ts"));
    assert_eq!(response.files[0].matched_by, "suffix");
    assert!(response.unmatched_files.is_empty());
    let _ = fs::remove_file(path);
  }

  #[test]
  fn ambiguous_suffix_goes_to_unmatched_files() {
    let (store, memory, path) = store_with(
      vec![
        node("fn:a/src/users.ts#f", "fn", "a/src/users.ts", Some(1)),
        node("fn:b/src/users.ts#g", "fn", "b/src/users.ts", Some(1)),
      ],
      vec![],
    );
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    assert_eq!(response.files[0].matched_by, "ambiguous");
    assert_eq!(response.files[0].path, None);
    assert_eq!(response.unmatched_files, vec!["src/users.ts".to_owned()]);
    assert_eq!(response.summary.files_matched, 0);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn unknown_and_directory_inputs_are_reported() {
    let (store, memory, path) = fixture();
    let directory = std::env::temp_dir().join(format!("ctxspan-impact-dir-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let directory = directory.to_string_lossy().to_string();

    let response = run(&store, &memory, &query(&["src/nope.ts", &directory]));
    assert_eq!(response.files[0].matched_by, "none");
    assert_eq!(response.files[1].matched_by, "directory");
    assert_eq!(response.unmatched_files.len(), 2);
    assert_eq!(response.summary.files, 2);
    assert_eq!(response.summary.files_unmatched, 2);
    assert!(response.next_step.is_some());

    let _ = fs::remove_file(path);
    let _ = fs::remove_dir_all(&directory);
  }

  #[test]
  fn seeds_skip_file_mod_pkg_migration() {
    let (store, memory, path) = fixture();
    let response = run(
      &store,
      &memory,
      &query(&["src/users.ts", "migrations/001_users.sql"]),
    );
    let changed: Vec<&str> = response
      .changed
      .iter()
      .map(|node| node.id.as_str())
      .collect();
    // Global (path, line, id) order, not input order.
    assert_eq!(
      changed,
      vec![
        "table:public.users",
        "column:public.users.user_id",
        "column:public.users.email",
        "fn:src/users.ts#createUser",
        "fn:src/users.ts#getUser",
      ]
    );
    let _ = fs::remove_file(path);
  }

  #[test]
  fn changed_order_is_input_order_independent() {
    let (store, memory, path) = fixture();
    let forward = run(&store, &memory, &query(&["src/app.ts", "src/users.ts"]));
    let backward = run(&store, &memory, &query(&["src/users.ts", "src/app.ts"]));
    assert_eq!(forward.changed, backward.changed);
    let changed: Vec<(&str, u32, &str)> = forward
      .changed
      .iter()
      .map(|node| {
        (
          node.path.as_deref().unwrap_or(""),
          node.line.unwrap_or(0),
          node.id.as_str(),
        )
      })
      .collect();
    let mut sorted = changed.clone();
    sorted.sort();
    assert_eq!(changed, sorted);
    assert_eq!(
      target(&forward, "table:public.users").unwrap().distance,
      target(&backward, "table:public.users").unwrap().distance
    );
    let _ = fs::remove_file(path);
  }

  #[test]
  fn fallback_seed_is_module_node() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/types.d.ts"]));
    let changed: Vec<&str> = response
      .changed
      .iter()
      .map(|node| node.id.as_str())
      .collect();
    // The module node carries the import edges; a dead `file:` seed would make
    // a real config change look like "nothing is affected".
    assert_eq!(changed, vec!["mod:src/types"]);
    assert!(response
      .next_step
      .as_deref()
      .unwrap_or_default()
      .contains("not proof"));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn incoming_and_effects_are_merged() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));

    let route = target(&response, "route:POST /api/users").unwrap();
    assert_eq!(route.distance, 1);
    assert_eq!(route.direction, "dependent");
    assert_eq!(route.relation.as_deref(), Some("HANDLES"));
    assert_eq!(route.severity, ImpactSeverity::Critical);

    let column = target(&response, "column:public.users.user_id").unwrap();
    assert_eq!(column.distance, 1);
    assert_eq!(column.direction, "effect");
    assert_eq!(column.relation.as_deref(), Some("WRITES"));

    assert!(!ids(&response).contains(&"fn:src/users.ts#createUser"));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn does_not_expand_out_of_data_nodes() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    // `patchUser` only touches the same column from the other side.
    assert!(!ids(&response).contains(&"fn:src/admin.ts#patchUser"));
    assert!(!ids(&response).contains(&"route:PUT /api/admin/users"));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn route_seed_reaches_handler_and_data() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/app.ts"]));
    assert_eq!(
      target(&response, "fn:src/users.ts#createUser")
        .unwrap()
        .distance,
      1
    );
    assert_eq!(
      target(&response, "column:public.users.user_id")
        .unwrap()
        .distance,
      2
    );
    let _ = fs::remove_file(path);
  }

  #[test]
  fn gql_seed_reaches_resolver_and_data() {
    let (store, memory, path) = store_with(
      vec![
        node("gql:Query.users", "gql", "schema.graphql", Some(6)),
        node(
          "fn:src/users.resolver.ts#users",
          "fn",
          "src/users.resolver.ts",
          Some(5),
        ),
        node(
          "table:public.users",
          "table",
          "migrations/001_users.sql",
          Some(1),
        ),
      ],
      vec![
        Edge::new(
          "gql:Query.users",
          "fn:src/users.resolver.ts#users",
          "RESOLVES",
          0.9,
        ),
        Edge::new(
          "fn:src/users.resolver.ts#users",
          "table:public.users",
          "READS",
          0.9,
        ),
      ],
    );
    let response = run(&store, &memory, &query(&["schema.graphql"]));
    assert_eq!(
      target(&response, "fn:src/users.resolver.ts#users")
        .unwrap()
        .distance,
      1
    );
    assert_eq!(target(&response, "table:public.users").unwrap().distance, 2);
    assert!(response.unlinked.is_empty());
    let _ = fs::remove_file(path);
  }

  #[test]
  fn min_distance_and_best_via_win() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    let table = target(&response, "table:public.users").unwrap();
    assert_eq!(table.distance, 1);
    // WRITES 0.9 (createUser) beats READS 0.8 (getUser) at the same distance.
    assert_eq!(table.via, vec!["fn:src/users.ts#createUser".to_owned()]);
    assert_eq!(table.confidence, Some(0.9));
    assert_eq!(table.via_kinds, vec!["WRITES".to_owned()]);
    let _ = fs::remove_file(path);
  }

  /// A route seed reaches the table at distance 2 (route → handler → data) while the
  /// handler is itself a seed at distance 1. The closer path must win even though it
  /// was inserted after the route walk.
  #[test]
  fn closer_effect_path_wins_over_route_reach() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/app.ts", "src/users.ts"]));
    for id in ["table:public.users", "column:public.users.user_id"] {
      let item = target(&response, id).unwrap();
      assert_eq!(item.distance, 1, "{id}");
      assert_eq!(item.direction, "effect", "{id}");
      assert_eq!(
        item.via,
        vec!["fn:src/users.ts#createUser".to_owned()],
        "{id}"
      );
      assert_eq!(item.relation.as_deref(), Some("WRITES"), "{id}");
      assert_eq!(item.confidence, Some(0.9), "{id}");
      assert!(
        !item.via.iter().any(|via| via.starts_with("route:")),
        "{id}"
      );
    }
    let _ = fs::remove_file(path);
  }

  /// At equal distance a `dependent` (incoming) edge beats a stronger `effect` one.
  #[test]
  fn dependent_wins_at_equal_distance() {
    let (store, memory, path) = store_with(
      vec![
        node("route:POST /api/other", "route", "src/a.ts", Some(1)),
        node("route:POST /api/users", "route", "src/b.ts", Some(1)),
        node("fn:src/x.ts#caller", "fn", "src/x.ts", Some(1)),
      ],
      vec![
        // The caller is a dependent of the changed route (incoming CALLS), 0.6.
        Edge::new("fn:src/x.ts#caller", "route:POST /api/users", "CALLS", 0.6),
        // The other changed route handles it (outgoing effect), 0.95.
        Edge::new(
          "route:POST /api/other",
          "fn:src/x.ts#caller",
          "HANDLES",
          0.95,
        ),
      ],
    );
    let response = run(&store, &memory, &query(&["src/a.ts", "src/b.ts"]));
    let caller = target(&response, "fn:src/x.ts#caller").unwrap();
    assert_eq!(caller.distance, 1);
    assert_eq!(caller.direction, "dependent");
    assert_eq!(caller.confidence, Some(0.6));
    let _ = fs::remove_file(path);
  }

  /// `--limit 1` still has a slot for the nearest effect (the seed used to eat it).
  #[test]
  fn limit_one_keeps_nearest_effect() {
    let (store, memory, path) = store_with(
      vec![
        node("fn:src/a.ts#save", "fn", "src/a.ts", Some(1)),
        node("table:public.t", "table", "migrations/001.sql", Some(1)),
      ],
      vec![Edge::new(
        "fn:src/a.ts#save",
        "table:public.t",
        "WRITES",
        0.9,
      )],
    );
    let mut limited = query(&["src/a.ts"]);
    limited.limit = 1;
    let response = run(&store, &memory, &limited);
    assert_eq!(response.affected.len(), 1);
    assert_eq!(response.affected[0].node.id, "table:public.t");
    assert_eq!(response.affected[0].direction, "effect");
    assert_eq!(response.summary.omitted_by_limit, 0);
    assert!(!response.summary.partial);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn confidence_is_min_along_path() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    let component = target(&response, "component:src/RegisterForm.tsx#RegisterForm").unwrap();
    assert_eq!(component.distance, 2);
    assert_eq!(component.confidence, Some(0.7));
    assert_eq!(
      component.via,
      vec![
        "fn:src/users.ts#createUser".to_owned(),
        "route:POST /api/users".to_owned()
      ]
    );
    assert_eq!(component.direction, "dependent");
    let _ = fs::remove_file(path);
  }

  #[test]
  fn test_targets_hidden_until_include_tests() {
    let (store, memory, path) = fixture();
    let default = run(&store, &memory, &query(&["src/users.ts"]));
    assert!(!ids(&default).contains(&"fn:src/users.spec.ts#testCreate"));

    let mut with_tests = query(&["src/users.ts"]);
    with_tests.include_tests = true;
    let with_tests = run(&store, &memory, &with_tests);
    assert!(ids(&with_tests).contains(&"fn:src/users.spec.ts#testCreate"));

    let excluded = run(&store, &memory, &query(&["src/users.spec.ts"]));
    assert_eq!(
      excluded.excluded_test_files,
      vec!["src/users.spec.ts".to_owned()]
    );
    assert_eq!(excluded.files[0].matched_by, "test_excluded");
    assert!(excluded.changed.is_empty());
    assert!(excluded.affected.is_empty());
    let _ = fs::remove_file(path);
  }

  #[test]
  fn ranking_is_deterministic_and_ordered() {
    let (store, memory, path) = fixture();
    let first = run(&store, &memory, &query(&["src/users.ts"]));
    let second = run(&store, &memory, &query(&["src/users.ts"]));
    assert_eq!(first.affected, second.affected);

    let priorities: Vec<(ImpactSeverity, usize)> = first
      .affected
      .iter()
      .map(|item| (item.severity, item.distance))
      .collect();
    let mut sorted = priorities.clone();
    sorted.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    assert_eq!(priorities, sorted);

    // routes come before functions at the same distance
    let order = ids(&first);
    let route_pos = order
      .iter()
      .position(|id| id.starts_with("route:"))
      .unwrap();
    let fn_pos = order.iter().position(|id| id.starts_with("fn:")).unwrap();
    assert!(route_pos < fn_pos);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn limit_sets_partial_and_omitted() {
    let (store, memory, path) = fixture();
    let mut limited = query(&["src/users.ts"]);
    limited.limit = 1;
    let response = run(&store, &memory, &limited);
    assert!(response.summary.partial);
    assert!(response.summary.omitted_by_limit > 0);
    assert_eq!(response.affected.len(), 1);
    assert_eq!(response.summary.affected_nodes, 1);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn unlinked_seed_reasons() {
    let (store, memory, path) = fixture();
    let response = run(
      &store,
      &memory,
      &query(&["src/util.ts", "migrations/001_users.sql"]),
    );
    let kind_of = |id: &str| {
      response
        .unlinked
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.reason_kind.as_str())
    };
    assert_eq!(kind_of("fn:src/util.ts#orphan"), Some("no_edges"));
    assert_eq!(
      kind_of("column:public.users.email"),
      Some("no_reads_writes")
    );
    // `user_id` and the table are written by changed code — not unlinked.
    assert_eq!(kind_of("column:public.users.user_id"), None);
    assert_eq!(kind_of("table:public.users"), None);

    let routes = run(&store, &memory, &query(&["src/app.ts"]));
    let delete = routes
      .unlinked
      .iter()
      .find(|item| item.id == "route:DELETE /api/users/:id")
      .unwrap();
    assert_eq!(delete.reason_kind, "no_handler");
    let _ = fs::remove_file(path);
  }

  #[test]
  fn empty_files_echo_query_and_next_step() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&[]));
    assert!(response.files.is_empty());
    assert!(response.changed.is_empty());
    assert!(response.affected.is_empty());
    assert_eq!(response.summary.files, 0);
    assert!(!response.summary.partial);
    assert!(response.next_step.is_some());
    assert_eq!(response.schema, IMPACT_SCHEMA);
    assert_eq!(response.advisory, IMPACT_ADVISORY);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn depth_over_max_is_an_error() {
    let (store, memory, path) = fixture();
    let mut deep = query(&["src/users.ts"]);
    deep.depth = MAX_NEIGHBORS_DEPTH + 1;
    let error = impact_with_memory(&store, &memory, &deep).unwrap_err();
    assert!(error.to_string().contains("exceeds maximum 5"));

    let mut bad_limit = query(&["src/users.ts"]);
    bad_limit.limit = 0;
    let error = impact_with_memory(&store, &memory, &bad_limit).unwrap_err();
    assert!(error.to_string().contains("outside 1..=500"));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn summary_counts_match_affected() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    let summary = &response.summary;
    assert_eq!(summary.affected_nodes, response.affected.len());
    assert_eq!(summary.changed_nodes, response.changed.len());
    assert_eq!(summary.seeds, response.changed.len());
    assert_eq!(
      summary.routes
        + summary.gql
        + summary.tables
        + summary.columns
        + summary.collections
        + summary.ch_tables
        + summary.ch_columns
        + summary.env
        + summary.topics
        + summary.queues
        + summary.exchanges
        + summary.components
        + summary.hooks
        + summary.functions
        + summary.other,
      response.affected.len()
    );
    assert_eq!(summary.routes, 2);
    assert_eq!(summary.tables, 1);
    assert_eq!(summary.columns, 1);
    assert_eq!(summary.components, 1);
    let severity_sum = summary.severity_counts.critical
      + summary.severity_counts.high
      + summary.severity_counts.medium
      + summary.severity_counts.low;
    assert_eq!(severity_sum, response.affected.len());
    assert_eq!(
      summary.worst_severity,
      response.affected.iter().map(|item| item.severity).max()
    );
    let _ = fs::remove_file(path);
  }

  #[test]
  fn single_graph_json_omits_workspace_and_zero_counters() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    let json = serde_json::to_value(&response).unwrap();
    assert!(json.get("workspace").is_none());
    assert!(json.get("ambiguous_repo_files").is_none());
    let summary = json.get("summary").unwrap();
    for key in ["cross_repo_targets", "cross_repo_roots", "http_calls"] {
      assert!(summary.get(key).is_none(), "summary.{key} leaked into JSON");
    }
    let _ = fs::remove_file(path);
  }

  // --- P-06 severity / ranking / checklist / summary ----------------------

  #[test]
  fn severity_threshold_table() {
    let cases = [
      (1, "route", "dependent", ImpactSeverity::Critical),
      (2, "route", "dependent", ImpactSeverity::Critical),
      (3, "route", "dependent", ImpactSeverity::High),
      (4, "route", "dependent", ImpactSeverity::Medium),
      (1, "table", "effect", ImpactSeverity::Critical),
      (2, "table", "effect", ImpactSeverity::High),
      (3, "table", "effect", ImpactSeverity::Medium),
      (4, "table", "effect", ImpactSeverity::Low),
      (1, "fn", "dependent", ImpactSeverity::Medium),
      (2, "component", "dependent", ImpactSeverity::High),
      (1, "component", "effect", ImpactSeverity::Medium),
      (3, "component", "effect", ImpactSeverity::Low),
      (1, "slice", "dependent", ImpactSeverity::Low),
    ];
    for (distance, kind, direction, expected) in cases {
      let actual = severity_for(distance, kind, direction, None, None, &[], Some("src/x.ts"));
      assert_eq!(actual, expected, "{kind} {direction} d{distance}");
    }
  }

  #[test]
  fn severity_read_effect_is_downgraded() {
    let read = severity_for(
      1,
      "table",
      "effect",
      Some("READS"),
      Some(0.9),
      &[],
      Some("x.sql"),
    );
    let write = severity_for(
      1,
      "table",
      "effect",
      Some("WRITES"),
      Some(0.9),
      &[],
      Some("x.sql"),
    );
    assert_eq!(read, ImpactSeverity::High);
    assert_eq!(write, ImpactSeverity::Critical);
  }

  #[test]
  fn severity_low_confidence_downgrades_one_level() {
    let weak = severity_for(
      1,
      "route",
      "dependent",
      Some("HANDLES"),
      Some(0.79),
      &[],
      Some("a.ts"),
    );
    let edge = severity_for(
      1,
      "route",
      "dependent",
      Some("HANDLES"),
      Some(0.80),
      &[],
      Some("a.ts"),
    );
    assert_eq!(weak, ImpactSeverity::High);
    assert_eq!(edge, ImpactSeverity::Critical);
  }

  #[test]
  fn severity_is_low_for_test_paths() {
    let severity = severity_for(
      1,
      "route",
      "dependent",
      Some("HANDLES"),
      Some(0.9),
      &[],
      Some("src/users.spec.ts"),
    );
    assert_eq!(severity, ImpactSeverity::Low);
  }

  #[test]
  fn severity_import_only_chain_is_low() {
    let severity = severity_for(
      1,
      "mod",
      "dependent",
      Some("IMPORTS"),
      Some(0.9),
      &["IMPORTS".to_owned()],
      Some("src/app.ts"),
    );
    assert_eq!(severity, ImpactSeverity::Low);
  }

  #[test]
  fn severity_without_confidence_is_not_downgraded() {
    let severity = severity_for(
      1,
      "route",
      "dependent",
      Some("HANDLES"),
      None,
      &[],
      Some("a.ts"),
    );
    assert_eq!(severity, ImpactSeverity::Critical);
  }

  #[test]
  fn targets_are_ranked_severity_first() {
    let (store, memory, path) = fixture();
    let first = run(&store, &memory, &query(&["src/users.ts"]));
    let second = run(&store, &memory, &query(&["src/users.ts"]));
    assert_eq!(first.affected, second.affected);

    let severities: Vec<ImpactSeverity> = first.affected.iter().map(|item| item.severity).collect();
    let mut sorted = severities.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(severities, sorted);
    assert_eq!(severities.first(), Some(&ImpactSeverity::Critical));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn checklist_is_top_ten_with_why() {
    let mut nodes = vec![node("fn:src/a.ts#seed", "fn", "src/a.ts", Some(1))];
    let mut edges = Vec::new();
    for index in 0..12 {
      let id = format!("route:GET /api/r{index}");
      nodes.push(node(&id, "route", "src/app.ts", Some(index + 2)));
      edges.push(Edge::new(&id, "fn:src/a.ts#seed", "HANDLES", 0.9));
    }
    let (store, memory, path) = store_with(nodes, edges);
    let response = run(&store, &memory, &query(&["src/a.ts"]));
    assert_eq!(response.affected.len(), 12);
    assert_eq!(response.checklist.len(), DEFAULT_CHECKLIST_LIMIT);
    for (index, item) in response.checklist.iter().enumerate() {
      assert_eq!(item.rank, index + 1);
      assert_eq!(item.node.id, response.affected[index].node.id);
      assert!(item.why.contains("distance"));
      assert!(item.why.contains("HANDLES"));
      assert!(!item.via.is_empty());
    }
    let _ = fs::remove_file(path);
  }

  #[test]
  fn summary_severity_and_confidence_stats() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/users.ts"]));
    let summary = &response.summary;
    let total = summary.severity_counts.critical
      + summary.severity_counts.high
      + summary.severity_counts.medium
      + summary.severity_counts.low;
    assert_eq!(total, response.affected.len());
    assert_eq!(
      summary.worst_severity,
      response.affected.iter().map(|item| item.severity).max()
    );

    let mut values: Vec<f32> = response
      .affected
      .iter()
      .filter_map(|item| item.confidence)
      .collect();
    values.sort_by(f32::total_cmp);
    assert_eq!(summary.confidence_samples, values.len());
    assert_eq!(summary.min_confidence, values.first().copied());
    assert_eq!(
      summary.low_confidence_edges,
      response
        .affected
        .iter()
        .filter(|item| item.confidence.is_some_and(|value| value < 0.8))
        .count()
    );
    let _ = fs::remove_file(path);
  }

  #[test]
  fn summary_stats_follow_the_page() {
    let (store, memory, path) = fixture();
    let mut limited = query(&["src/users.ts"]);
    limited.limit = 1;
    let response = run(&store, &memory, &limited);
    assert_eq!(response.affected.len(), 1);
    let summary = &response.summary;
    let total = summary.severity_counts.critical
      + summary.severity_counts.high
      + summary.severity_counts.medium
      + summary.severity_counts.low;
    assert_eq!(total, 1);
    assert_eq!(summary.worst_severity, Some(response.affected[0].severity));
    assert_eq!(
      summary.confidence_samples,
      usize::from(response.affected[0].confidence.is_some())
    );
    assert_eq!(response.checklist.len(), 1);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn summary_without_confidence_has_none() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&["src/types.d.ts"]));
    assert!(response.affected.is_empty());
    assert_eq!(response.summary.min_confidence, None);
    assert_eq!(response.summary.median_confidence, None);
    assert_eq!(response.summary.low_confidence_edges, 0);
    assert_eq!(response.summary.confidence_samples, 0);
    assert!(response.checklist.is_empty());
    let _ = fs::remove_file(path);
  }

  #[test]
  fn test_targets_excluded_count() {
    let (store, memory, path) = fixture();
    let default = run(&store, &memory, &query(&["src/users.ts"]));
    assert_eq!(default.summary.test_targets_excluded, 1);

    let mut with_tests = query(&["src/users.ts"]);
    with_tests.include_tests = true;
    let with_tests = run(&store, &memory, &with_tests);
    assert_eq!(with_tests.summary.test_targets_excluded, 0);
    assert!(ids(&with_tests).contains(&"fn:src/users.spec.ts#testCreate"));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn empty_impact_has_empty_checklist() {
    let (store, memory, path) = fixture();
    let response = run(&store, &memory, &query(&[]));
    assert!(response.checklist.is_empty());
    assert_eq!(response.summary.worst_severity, None);
    let _ = fs::remove_file(path);
  }

  #[test]
  fn limit_keeps_severity_first() {
    let (store, memory, path) = fixture();
    let all = run(&store, &memory, &query(&["src/users.ts"]));
    let mut limited = query(&["src/users.ts"]);
    limited.limit = 1;
    let page = run(&store, &memory, &limited);
    assert_eq!(page.affected[0].severity, all.affected[0].severity);
    assert_eq!(page.affected[0].severity, ImpactSeverity::Critical);
    let _ = fs::remove_file(path);
  }

  /// A `low` d1 importer must not consume the only page slot: traversal is
  /// capped independently of `--limit`, so the `high` d3 route survives.
  #[test]
  fn limit_keeps_farther_high_target() {
    let (store, memory, path) = store_with(
      vec![
        node("fn:src/leaf.ts#leaf", "fn", "src/leaf.ts", Some(1)),
        node("mod:src/importer", "mod", "src/importer.ts", None),
        node("fn:src/deep.ts#caller", "fn", "src/deep.ts", Some(1)),
        node("fn:src/deep.ts#handler", "fn", "src/deep.ts", Some(5)),
        node("route:GET /api/deep", "route", "src/routes.ts", Some(3)),
      ],
      vec![
        Edge::new("mod:src/importer", "fn:src/leaf.ts#leaf", "IMPORTS", 0.9),
        Edge::new("fn:src/deep.ts#caller", "fn:src/leaf.ts#leaf", "CALLS", 0.9),
        Edge::new(
          "fn:src/deep.ts#handler",
          "fn:src/deep.ts#caller",
          "CALLS",
          0.9,
        ),
        Edge::new(
          "route:GET /api/deep",
          "fn:src/deep.ts#handler",
          "HANDLES",
          0.9,
        ),
      ],
    );
    let full = run(&store, &memory, &query(&["src/leaf.ts"]));
    assert_eq!(full.affected.len(), 4);

    let mut limited = query(&["src/leaf.ts"]);
    limited.limit = 1;
    let page = run(&store, &memory, &limited);
    assert_eq!(page.affected.len(), 1);
    assert_eq!(page.affected[0].node.id, "route:GET /api/deep");
    assert_eq!(page.affected[0].severity, ImpactSeverity::High);
    assert_eq!(page.summary.omitted_by_limit, 3);
    assert!(page.summary.partial);
    // The page plus everything omitted adds up to the full candidate set.
    assert_eq!(
      page.affected.len() + page.summary.omitted_by_limit,
      full.affected.len()
    );
    let _ = fs::remove_file(path);
  }

  #[test]
  fn nested_gql_seed_reaches_collection() {
    let (store, memory, path) = store_with(
      vec![
        node(
          "mod:src/schema/queries/job",
          "mod",
          "src/schema/queries/job.js",
          None,
        ),
        node("gql:Query.job", "gql", "src/schema/queries/job.js", Some(5)),
        node(
          "gql:Query.job.list",
          "gql",
          "src/schema/queries/job.js",
          Some(5),
        ),
        node(
          "fn:src/services/JobService.ts#JobService.list",
          "fn",
          "src/services/JobService.ts",
          Some(8),
        ),
        node("collection:Job", "collection", "src/models/Job.js", Some(3)),
      ],
      vec![
        Edge::new(
          "gql:Query.job",
          "fn:src/services/JobService.ts#JobService.list",
          "RESOLVES",
          0.85,
        ),
        Edge::new("gql:Query.job.list", "collection:Job", "READS", 0.85),
      ],
    );
    let response = run(&store, &memory, &query(&["src/schema/queries/job.js"]));
    let collection = target(&response, "collection:Job").expect("collection:Job in impact");
    assert_eq!(collection.distance, 1);
    assert_eq!(collection.relation.as_deref(), Some("READS"));
    // A nested field with a data edge is linked, not `no_resolver`.
    assert!(response
      .unlinked
      .iter()
      .all(|item| item.id != "gql:Query.job.list"));
    let _ = fs::remove_file(path);
  }

  #[test]
  fn unlinked_reason_is_root_only_for_gql() {
    let (store, memory, path) = store_with(
      vec![
        node(
          "gql:Query.orphan",
          "gql",
          "src/schema/queries/orphan.js",
          Some(5),
        ),
        node(
          "gql:Query.loose.list",
          "gql",
          "src/schema/queries/loose.js",
          Some(5),
        ),
      ],
      vec![],
    );
    let response = run(
      &store,
      &memory,
      &query(&[
        "src/schema/queries/orphan.js",
        "src/schema/queries/loose.js",
      ]),
    );
    let reason = |id: &str| {
      response
        .unlinked
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.reason_kind.as_str())
    };
    assert_eq!(reason("gql:Query.orphan"), Some("no_resolver"));
    // Nested: RESOLVES is not required; the leaf simply has no edges.
    assert_eq!(reason("gql:Query.loose.list"), Some("no_edges"));
    let _ = fs::remove_file(path);
  }
}
