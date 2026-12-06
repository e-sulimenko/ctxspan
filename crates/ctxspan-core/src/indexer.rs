use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use ctxspan_config::ExtractOptions;
use serde::{Deserialize, Serialize};

use crate::discover;
use crate::extractor::{ExtractContext, ExtractResult, Extractor};
use crate::hash::hash_file;
use crate::parallel::{self, PanicError};
use crate::progress::ProgressState;
use crate::store::GraphStore;
use crate::EXTRACTOR_FINGERPRINT;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPlan {
  pub repo_root: PathBuf,
  pub files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexOptions {
  pub force: bool,
  pub incremental: bool,
  /// Resolved worker count; `1` (default) keeps the library sequential.
  pub jobs: usize,
  /// Wall time spent in `plan` by the caller (the library cannot measure it).
  pub discover_ms: u64,
}

impl Default for IndexOptions {
  fn default() -> Self {
    Self {
      force: false,
      incremental: true,
      jobs: 1,
      discover_ms: 0,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractorFailure {
  pub name: String,
  pub message: String,
  pub panicked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractorTiming {
  pub name: String,
  pub files: usize,
  pub nodes: usize,
  pub edges: usize,
  pub extract_ms: u64,
  pub write_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexTimings {
  pub discover_ms: u64,
  pub hash_ms: u64,
  pub load_ms: u64,
  pub extract_ms: u64,
  pub write_ms: u64,
  pub total_ms: u64,
  pub jobs: usize,
  pub extractors: Vec<ExtractorTiming>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexMode {
  Full,
  Incremental,
  Noop,
}

impl IndexMode {
  pub fn as_str(self) -> &'static str {
    match self {
      IndexMode::Full => "full",
      IndexMode::Incremental => "incremental",
      IndexMode::Noop => "noop",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexReport {
  pub files_discovered: usize,
  pub files_indexed: usize,
  pub files_skipped: usize,
  pub nodes: usize,
  pub edges: usize,
  pub mode: IndexMode,
  /// Why the graph was rebuilt from scratch, when the caller did not ask for it.
  pub rebuild_reason: Option<&'static str>,
  /// An extractor failed or panicked; the graph is usable but incomplete.
  pub partial: bool,
  pub failures: Vec<ExtractorFailure>,
  pub timings: IndexTimings,
}

/// Build an index plan: one repository walk for every supported extension.
pub fn plan(repo_root: &Path, extra_ignore: &[String]) -> Result<IndexPlan> {
  let repo_root = repo_root
    .canonicalize()
    .unwrap_or_else(|_| repo_root.to_path_buf());
  let files = discover::all_source_files(&repo_root, extra_ignore)?;
  Ok(IndexPlan { repo_root, files })
}

/// Compute content hashes for all files in the plan.
pub fn plan_hashes(plan: &IndexPlan) -> Result<HashMap<String, String>> {
  let mut hashes = HashMap::new();
  for relative in &plan.files {
    let absolute = plan.repo_root.join(relative);
    let hash = hash_file(&absolute)?;
    hashes.insert(normalize_path(relative), hash);
  }
  Ok(hashes)
}

fn normalize_path(path: &Path) -> String {
  path.to_string_lossy().replace('\\', "/")
}

const INVALIDATION_EDGE_KINDS: &[&str] = &["CALLS", "IMPORTS"];

/// Run extractors over an index plan and merge nodes/edges.
pub fn extract(plan: &IndexPlan, extractors: &[&dyn Extractor]) -> Result<ExtractResult> {
  let ctx = ExtractContext::new(plan.repo_root.clone(), plan.files.clone());
  extract_with_context(&ctx, extractors)
}

/// O(n) ordered dedupe: the first occurrence wins, exactly like the previous
/// quadratic scan, but without the growing linear lookup.
#[derive(Default)]
struct OrderedSet {
  node_ids: HashSet<String>,
  edge_keys: HashSet<(String, String, String)>,
}

impl OrderedSet {
  fn new(result: &ExtractResult) -> Self {
    let mut set = Self::default();
    set.extend(result);
    set
  }

  fn extend(&mut self, result: &ExtractResult) {
    for node in &result.nodes {
      self.node_ids.insert(node.id.clone());
    }
    for edge in &result.edges {
      self
        .edge_keys
        .insert((edge.src.clone(), edge.dst.clone(), edge.kind.clone()));
    }
  }

  fn push_nodes(&mut self, merged: &mut ExtractResult, nodes: &[crate::graph::Node]) {
    for node in nodes {
      if self.node_ids.insert(node.id.clone()) {
        merged.nodes.push(node.clone());
      }
    }
  }

  fn push_edges(&mut self, merged: &mut ExtractResult, edges: &[crate::graph::Edge]) {
    for edge in edges {
      if self
        .edge_keys
        .insert((edge.src.clone(), edge.dst.clone(), edge.kind.clone()))
      {
        merged.edges.push(edge.clone());
      }
    }
  }
}

fn merge_results(seen: &mut OrderedSet, merged: &mut ExtractResult, result: &ExtractResult) {
  seen.push_nodes(merged, &result.nodes);
  seen.push_edges(merged, &result.edges);
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
  if let Some(message) = payload.downcast_ref::<&str>() {
    (*message).to_owned()
  } else if let Some(message) = payload.downcast_ref::<String>() {
    message.clone()
  } else {
    "extractor panicked".to_owned()
  }
}

/// Run one extractor, sharding `ctx.files` only when it opted in.
fn run_extractor(ctx: &ExtractContext, extractor: &dyn Extractor) -> Result<ExtractResult> {
  let outcome = catch_unwind(AssertUnwindSafe(|| run_extractor_inner(ctx, extractor)));
  match outcome {
    Ok(result) => result,
    Err(payload) => Err(anyhow::Error::new(PanicError {
      message: panic_message(payload),
      file: None,
    })),
  }
}

fn run_extractor_inner(ctx: &ExtractContext, extractor: &dyn Extractor) -> Result<ExtractResult> {
  if !extractor.per_file_independent() || ctx.jobs <= 1 {
    return extractor.extract(ctx);
  }
  let ranges = parallel::chunk_ranges(ctx.files.len(), ctx.jobs);
  if ranges.len() <= 1 {
    return extractor.extract(ctx);
  }

  let parts: Vec<Result<ExtractResult>> = std::thread::scope(|scope| {
    let mut handles = Vec::with_capacity(ranges.len());
    for &(start, end) in &ranges {
      let shard = ctx.with_files(ctx.files[start..end].to_vec());
      handles.push(scope.spawn(move || {
        catch_unwind(AssertUnwindSafe(|| extractor.extract(&shard))).map_err(|payload| {
          anyhow::Error::new(PanicError {
            message: panic_message(payload),
            file: Some(format!("files[{start}..{end}]")),
          })
        })?
      }));
    }
    handles
      .into_iter()
      .map(|handle| match handle.join() {
        Ok(result) => result,
        Err(payload) => Err(anyhow::Error::new(PanicError {
          message: panic_message(payload),
          file: None,
        })),
      })
      .collect()
  });

  // Preserve plan order: shards are contiguous, so concatenation is the order a
  // sequential run produces. Dedupe first-wins across shards exactly like the
  // extractor's own `push_node` / `push_edge`, otherwise a node emitted twice
  // (e.g. an env var seen in a `.env.example` and again in code) would reach
  // SQLite twice and the later `line` would win only under `--jobs > 1`.
  let mut merged = ExtractResult::default();
  let mut node_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
  let mut edge_keys: std::collections::HashSet<(String, String, String)> =
    std::collections::HashSet::new();
  let mut first_error: Option<(usize, anyhow::Error)> = None;
  for (position, part) in parts.into_iter().enumerate() {
    match part {
      Ok(result) => {
        for node in result.nodes {
          if node_ids.insert(node.id.clone()) {
            merged.nodes.push(node);
          }
        }
        for edge in result.edges {
          if edge_keys.insert((edge.src.clone(), edge.dst.clone(), edge.kind.clone())) {
            merged.edges.push(edge);
          }
        }
      }
      Err(err) => {
        if first_error.is_none() {
          first_error = Some((position, err));
        }
      }
    }
  }
  match first_error {
    Some((_, err)) => Err(err),
    None => Ok(merged),
  }
}

struct ExtractorOutput {
  name: String,
  result: ExtractResult,
  timing: ExtractorTiming,
}

struct ExtractStage {
  merged: ExtractResult,
  outputs: Vec<ExtractorOutput>,
  failures: Vec<ExtractorFailure>,
  extract_ms: u64,
}

fn run_extractor_stage(
  ctx: &ExtractContext,
  extractors: &[&dyn Extractor],
  jobs: usize,
  extract_options: &ExtractOptions,
  progress: Option<&Arc<ProgressState>>,
) -> ExtractStage {
  let mut merged = ExtractResult::default();
  let mut merged_seen = OrderedSet::default();
  let mut accumulated = ExtractResult {
    nodes: ctx.seed_nodes.clone(),
    edges: ctx.seed_edges.clone(),
  };
  let mut accumulated_seen = OrderedSet::new(&accumulated);
  let mut outputs = Vec::new();
  let mut failures = Vec::new();
  let mut extract_ms = 0u64;

  for (position, extractor) in extractors.iter().enumerate() {
    let step_ctx = ExtractContext::with_seed(
      ctx.repo_root.clone(),
      ctx.files.clone(),
      accumulated.nodes.clone(),
      accumulated.edges.clone(),
    )
    .with_all_files(ctx.all_files.clone())
    .with_options(extract_options.clone())
    .with_jobs(jobs)
    .with_progress(progress.cloned());
    let files = extractor.files_of_interest(&ctx.files);
    let files_count = files.len();
    if let Some(progress) = progress {
      progress.begin_extractor(
        position + 1,
        extractors.len(),
        extractor.name(),
        files_count,
      );
    }
    let start = Instant::now();
    let outcome = run_extractor(&step_ctx, *extractor);
    extract_ms += start.elapsed().as_millis() as u64;
    if let Some(progress) = progress {
      progress.finish_extractor();
    }

    match outcome {
      Ok(result) => {
        let timing = ExtractorTiming {
          name: extractor.name().to_owned(),
          files: files_count,
          nodes: result.nodes.len(),
          edges: result.edges.len(),
          extract_ms: start.elapsed().as_millis() as u64,
          write_ms: 0,
        };
        merge_results(&mut merged_seen, &mut merged, &result);
        merge_results(&mut accumulated_seen, &mut accumulated, &result);
        outputs.push(ExtractorOutput {
          name: extractor.name().to_owned(),
          result,
          timing,
        });
      }
      Err(err) => failures.push(ExtractorFailure {
        name: extractor.name().to_owned(),
        panicked: err.downcast_ref::<PanicError>().is_some(),
        message: err.to_string(),
      }),
    }
  }

  ExtractStage {
    merged,
    outputs,
    failures,
    extract_ms,
  }
}

fn write_outputs(
  store: &mut GraphStore,
  outputs: &mut [ExtractorOutput],
  delete_paths: &[String],
  replace_all: bool,
) -> Result<u64> {
  if outputs.is_empty() && delete_paths.is_empty() && !replace_all {
    return Ok(0);
  }
  let refs: Vec<(&str, &ExtractResult)> = outputs
    .iter()
    .map(|output| (output.name.as_str(), &output.result))
    .collect();
  let start = Instant::now();
  let write_ms = store.write_batch(&refs, delete_paths, replace_all)?;
  for (output, ms) in outputs.iter_mut().zip(write_ms) {
    output.timing.write_ms = ms;
  }
  Ok(start.elapsed().as_millis() as u64)
}

fn finish_timings(
  store: &GraphStore,
  mut timings: IndexTimings,
  outputs: &[ExtractorOutput],
) -> Result<IndexTimings> {
  timings.extractors = outputs.iter().map(|o| o.timing.clone()).collect();
  // Recorded after the graph write (and after hashes move) in one short
  // transaction, so `last_index` can never describe a graph from a failed run.
  store.record_index_run(&timings)?;
  Ok(timings)
}

/// Extract graph and persist to SQLite with default options.
///
/// Structural entry point: `run` is a thin wrapper over [`run_with`] that every
/// existing caller/test uses unchanged.
pub fn run(
  plan: &IndexPlan,
  extractors: &[&dyn Extractor],
  graph_db_path: &Path,
  options: IndexOptions,
) -> Result<IndexReport> {
  run_with(
    plan,
    extractors,
    graph_db_path,
    options,
    &ExtractOptions::default(),
  )
}

/// Extract graph and persist to SQLite, passing options into every extractor.
///
/// A `Err` or panic from one extractor is isolated: the remaining extractors
/// still run, `IndexReport::partial` becomes `true`, and file hashes are not
/// advanced so the next `index` retries the same files.
pub fn run_with(
  plan: &IndexPlan,
  extractors: &[&dyn Extractor],
  graph_db_path: &Path,
  options: IndexOptions,
  extract_options: &ExtractOptions,
) -> Result<IndexReport> {
  run_with_progress(
    plan,
    extractors,
    graph_db_path,
    options,
    extract_options,
    None,
  )
}

/// [`run_with`] plus a shared progress state the CLI can render.
pub fn run_with_progress(
  plan: &IndexPlan,
  extractors: &[&dyn Extractor],
  graph_db_path: &Path,
  options: IndexOptions,
  extract_options: &ExtractOptions,
  progress: Option<Arc<ProgressState>>,
) -> Result<IndexReport> {
  let total_start = Instant::now();
  let jobs = parallel::effective_jobs(options.jobs);

  let hash_start = Instant::now();
  let file_hashes = plan_hashes(plan)?;
  let hash_ms = hash_start.elapsed().as_millis() as u64;

  let discovered_paths: Vec<String> = plan.files.iter().map(|p| normalize_path(p)).collect();
  let files_discovered = discovered_paths.len();

  let load_start = Instant::now();
  let mut store = GraphStore::open(graph_db_path)?;
  let stored_hashes = store.all_file_hashes()?;
  let load_ms = load_start.elapsed().as_millis() as u64;

  // An extractor change can alter nodes/edges of unchanged files, so the file
  // hashes alone are not enough to trust an existing graph.
  let fingerprint_changed =
    store.extractor_fingerprint()?.as_deref() != Some(EXTRACTOR_FINGERPRINT);
  // A brand-new graph is rebuilt anyway; the note is only for an existing graph
  // that an older binary produced.
  let fingerprint_upgrade = fingerprint_changed && !stored_hashes.is_empty();
  let full_rebuild =
    options.force || !options.incremental || stored_hashes.is_empty() || fingerprint_changed;

  let mut timings = IndexTimings {
    discover_ms: options.discover_ms,
    hash_ms,
    load_ms,
    jobs,
    ..IndexTimings::default()
  };

  if full_rebuild {
    let ctx = ExtractContext::new(plan.repo_root.clone(), plan.files.clone());
    let stage = run_extractor_stage(&ctx, extractors, jobs, extract_options, progress.as_ref());
    let partial = !stage.failures.is_empty();

    let mut outputs = stage.outputs;
    timings.extract_ms = stage.extract_ms;
    timings.write_ms = write_outputs(&mut store, &mut outputs, &[], true)?;

    if !partial {
      let mut hash_entries: Vec<(String, String)> = file_hashes
        .iter()
        .map(|(p, h)| (p.clone(), h.clone()))
        .collect();
      hash_entries.sort_by(|a, b| a.0.cmp(&b.0));
      store.replace_file_hashes(&hash_entries)?;
      store.set_extractor_fingerprint(EXTRACTOR_FINGERPRINT)?;
    }
    timings.total_ms = options.discover_ms + total_start.elapsed().as_millis() as u64;
    timings = finish_timings(&store, timings, &outputs)?;

    return Ok(IndexReport {
      files_discovered,
      files_indexed: files_discovered,
      files_skipped: 0,
      nodes: stage.merged.nodes.len(),
      edges: stage.merged.edges.len(),
      mode: IndexMode::Full,
      rebuild_reason: fingerprint_upgrade.then_some("extractor code changed"),
      partial,
      failures: stage.failures,
      timings,
    });
  }

  let discovered_set: HashSet<&String> = discovered_paths.iter().collect();
  let mut hash_changed_paths = Vec::new();
  let mut unchanged_paths = Vec::new();

  for path in &discovered_paths {
    match stored_hashes.get(path) {
      Some(stored) if stored == file_hashes.get(path).unwrap_or(&String::new()) => {
        unchanged_paths.push(path.clone());
      }
      _ => hash_changed_paths.push(path.clone()),
    }
  }

  let mut removed_paths: Vec<String> = stored_hashes
    .keys()
    .filter(|p| !discovered_set.contains(*p))
    .cloned()
    .collect();
  removed_paths.sort();

  let dependent_paths = store.dependent_paths(&hash_changed_paths, INVALIDATION_EDGE_KINDS)?;

  let mut to_index_set: HashSet<String> = hash_changed_paths.iter().cloned().collect();
  for path in dependent_paths {
    to_index_set.insert(path);
  }
  // Sorted so incremental runs see the same file order as a full rebuild.
  let mut to_index_paths: Vec<String> = to_index_set.into_iter().collect();
  to_index_paths.sort();

  let files_indexed = to_index_paths.len();
  let files_skipped = discovered_paths
    .len()
    .saturating_sub(files_indexed + removed_paths.len());

  if to_index_paths.is_empty() && removed_paths.is_empty() {
    timings.extract_ms = 0;
    timings.write_ms = 0;
    timings.total_ms = options.discover_ms + total_start.elapsed().as_millis() as u64;
    // Keep the last real extractor breakdown: a noop run did not extract
    // anything, and overwriting `meta.last_index` with an empty list would hide
    // which extractors produced the graph.
    store.mark_index_run()?;
    return Ok(IndexReport {
      files_discovered,
      files_indexed: 0,
      files_skipped,
      nodes: store.node_count()?,
      edges: store.edge_count()?,
      mode: IndexMode::Noop,
      rebuild_reason: None,
      partial: false,
      failures: Vec::new(),
      timings,
    });
  }

  let to_index_set: HashSet<&String> = to_index_paths.iter().collect();
  let removed_set: HashSet<&String> = removed_paths.iter().collect();
  let unchanged_paths: Vec<String> = discovered_paths
    .iter()
    .filter(|p| !to_index_set.contains(p) && !removed_set.contains(p))
    .cloned()
    .collect();

  let seed_nodes = store.nodes_with_paths(&unchanged_paths)?;
  let seed_node_ids: Vec<String> = seed_nodes.iter().map(|n| n.id.clone()).collect();
  let seed_edges = store.edges_touching_nodes(&seed_node_ids)?;

  let to_index_files: Vec<PathBuf> = to_index_paths.iter().map(PathBuf::from).collect();

  let ctx = ExtractContext::with_seed(
    plan.repo_root.clone(),
    to_index_files,
    seed_nodes,
    seed_edges,
  )
  .with_all_files(plan.files.clone());

  let delete_paths: Vec<String> = to_index_paths
    .iter()
    .chain(removed_paths.iter())
    .cloned()
    .collect();

  let stage = run_extractor_stage(&ctx, extractors, jobs, extract_options, progress.as_ref());
  let partial = !stage.failures.is_empty();
  timings.extract_ms = stage.extract_ms;

  let mut outputs = stage.outputs;
  timings.write_ms = write_outputs(&mut store, &mut outputs, &delete_paths, false)?;

  if !partial {
    if !hash_changed_paths.is_empty() {
      hash_changed_paths.sort();
      let hash_entries: Vec<(String, String)> = hash_changed_paths
        .iter()
        .filter_map(|p| file_hashes.get(p).map(|h| (p.clone(), h.clone())))
        .collect();
      store.upsert_file_hashes(&hash_entries)?;
    }
    store.delete_file_hashes(&removed_paths)?;
    store.set_extractor_fingerprint(EXTRACTOR_FINGERPRINT)?;
  }
  timings.total_ms = options.discover_ms + total_start.elapsed().as_millis() as u64;
  timings = finish_timings(&store, timings, &outputs)?;

  Ok(IndexReport {
    files_discovered,
    files_indexed,
    files_skipped,
    nodes: store.node_count()?,
    edges: store.edge_count()?,
    mode: IndexMode::Incremental,
    rebuild_reason: None,
    partial,
    failures: stage.failures,
    timings,
  })
}

fn extract_with_context(
  ctx: &ExtractContext,
  extractors: &[&dyn Extractor],
) -> Result<ExtractResult> {
  let mut merged = ExtractResult::default();
  let mut merged_seen = OrderedSet::default();
  let mut accumulated = ExtractResult {
    nodes: ctx.seed_nodes.clone(),
    edges: ctx.seed_edges.clone(),
  };
  let mut accumulated_seen = OrderedSet::new(&accumulated);
  for extractor in extractors {
    let step_ctx = ExtractContext::with_seed(
      ctx.repo_root.clone(),
      ctx.files.clone(),
      accumulated.nodes.clone(),
      accumulated.edges.clone(),
    )
    .with_all_files(ctx.all_files.clone())
    .with_jobs(ctx.jobs)
    .with_progress(ctx.progress.clone());
    let result = run_extractor(&step_ctx, *extractor)?;
    merge_results(&mut merged_seen, &mut merged, &result);
    merge_results(&mut accumulated_seen, &mut accumulated, &result);
  }
  Ok(merged)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::graph::Node;
  use std::fs;
  use std::time::{SystemTime, UNIX_EPOCH};

  #[derive(Debug, Default)]
  struct MockExtractor;

  impl Extractor for MockExtractor {
    fn name(&self) -> &str {
      "mock"
    }

    fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
      let mut nodes = Vec::new();
      for file in &ctx.files {
        let path = normalize_path(file);
        let id = format!("file:{path}");
        nodes.push(Node {
          id,
          kind: "file".to_owned(),
          name: None,
          path: Some(path),

          line: None,
        });
      }
      Ok(ExtractResult {
        nodes,
        edges: Vec::new(),
      })
    }
  }

  fn temp_dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
      "ctxspan-indexer-{}-{}",
      std::process::id(),
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
  }

  fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
  }

  #[test]
  fn extractors_accumulate_seed_between_runs() {
    #[derive(Debug, Default)]
    struct FirstExtractor;

    impl Extractor for FirstExtractor {
      fn name(&self) -> &str {
        "first"
      }

      fn extract(&self, _ctx: &ExtractContext) -> Result<ExtractResult> {
        Ok(ExtractResult {
          nodes: vec![Node {
            id: "seed:alpha".into(),
            kind: "test".into(),
            name: Some("alpha".into()),
            path: None,

            line: None,
          }],
          edges: Vec::new(),
        })
      }
    }

    #[derive(Debug, Default)]
    struct SecondExtractor;

    impl Extractor for SecondExtractor {
      fn name(&self) -> &str {
        "second"
      }

      fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
        assert!(ctx.seed_nodes.iter().any(|n| n.id == "seed:alpha"));
        Ok(ExtractResult::default())
      }
    }

    let ctx = ExtractContext::new(PathBuf::from("/tmp"), Vec::new());
    let first: &dyn Extractor = &FirstExtractor;
    let second: &dyn Extractor = &SecondExtractor;
    extract_with_context(&ctx, &[first, second]).unwrap();
  }

  #[test]
  fn incremental_second_run_skips_unchanged() {
    let root = temp_dir();
    write(&root.join("src/a.txt"), "content a");
    write(&root.join("src/b.txt"), "content b");

    // Use rust files discovery won't work - we need a custom plan
    let plan = IndexPlan {
      repo_root: root.clone(),
      files: vec![PathBuf::from("src/a.txt"), PathBuf::from("src/b.txt")],
    };

    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;
    let options = IndexOptions::default();

    let report1 = run(&plan, &[extractor], &db, options).unwrap();
    assert_eq!(report1.files_indexed, 2);
    assert_eq!(report1.files_skipped, 0);

    let report2 = run(&plan, &[extractor], &db, options).unwrap();
    assert_eq!(report2.files_indexed, 0);
    assert_eq!(report2.files_skipped, 2);

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn force_reindexes_all() {
    let root = temp_dir();
    write(&root.join("src/a.txt"), "content a");

    let plan = IndexPlan {
      repo_root: root.clone(),
      files: vec![PathBuf::from("src/a.txt")],
    };

    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;

    run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    let report = run(
      &plan,
      &[extractor],
      &db,
      IndexOptions {
        force: true,
        ..IndexOptions::default()
      },
    )
    .unwrap();
    assert_eq!(report.files_indexed, 1);
    assert_eq!(report.files_skipped, 0);
    assert!(!report.partial);

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn index_records_extractor_fingerprint() {
    let root = temp_dir();
    write(&root.join("src/a.txt"), "content a");
    let plan = IndexPlan {
      repo_root: root.clone(),
      files: vec![PathBuf::from("src/a.txt")],
    };
    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;

    run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    let store = GraphStore::open(&db).unwrap();
    assert_eq!(
      store.extractor_fingerprint().unwrap().as_deref(),
      Some(EXTRACTOR_FINGERPRINT)
    );

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn changed_extractor_fingerprint_forces_full_rebuild() {
    let root = temp_dir();
    write(&root.join("src/a.txt"), "content a");
    write(&root.join("src/b.txt"), "content b");
    let plan = IndexPlan {
      repo_root: root.clone(),
      files: vec![PathBuf::from("src/a.txt"), PathBuf::from("src/b.txt")],
    };
    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;

    run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    // Simulate a graph written by an older binary with different extractors.
    {
      let store = GraphStore::open(&db).unwrap();
      store.set_extractor_fingerprint("older-extractors").unwrap();
    }

    let report = run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    assert_eq!(report.mode, IndexMode::Full);
    assert_eq!(report.files_indexed, 2);
    assert_eq!(report.files_skipped, 0);
    assert_eq!(report.rebuild_reason, Some("extractor code changed"));

    let store = GraphStore::open(&db).unwrap();
    assert_eq!(
      store.extractor_fingerprint().unwrap().as_deref(),
      Some(EXTRACTOR_FINGERPRINT)
    );

    let _ = fs::remove_dir_all(&root);
  }

  #[derive(Debug)]
  struct FailingExtractor;

  impl Extractor for FailingExtractor {
    fn name(&self) -> &str {
      "failing"
    }

    fn extract(&self, _ctx: &ExtractContext) -> Result<ExtractResult> {
      anyhow::bail!("boom")
    }
  }

  #[derive(Debug)]
  struct PanickingExtractor;

  impl Extractor for PanickingExtractor {
    fn name(&self) -> &str {
      "panicking"
    }

    fn extract(&self, _ctx: &ExtractContext) -> Result<ExtractResult> {
      panic!("extractor exploded")
    }
  }

  fn single_file_plan(root: &Path) -> IndexPlan {
    write(&root.join("src/a.txt"), "content a");
    IndexPlan {
      repo_root: root.to_path_buf(),
      files: vec![PathBuf::from("src/a.txt")],
    }
  }

  #[test]
  fn failing_extractor_is_isolated() {
    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let good: &dyn Extractor = &MockExtractor;
    let failing: &dyn Extractor = &FailingExtractor;

    let report = run_with(
      &plan,
      &[good, failing],
      &db,
      IndexOptions::default(),
      &ExtractOptions::default(),
    )
    .unwrap();

    assert!(report.partial);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].name, "failing");
    assert!(!report.failures[0].panicked);
    assert!(report.failures[0].message.contains("boom"));
    assert_eq!(report.nodes, 1, "good extractor still produced nodes");

    let store = GraphStore::open(&db).unwrap();
    assert!(store.get_node("file:src/a.txt").unwrap().is_some());

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn panicking_extractor_is_isolated() {
    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let good: &dyn Extractor = &MockExtractor;
    let panicking: &dyn Extractor = &PanickingExtractor;

    let report = run_with(
      &plan,
      &[good, panicking],
      &db,
      IndexOptions::default(),
      &ExtractOptions::default(),
    )
    .unwrap();

    assert!(report.partial);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].name, "panicking");
    assert!(report.failures[0].panicked);
    assert!(report.failures[0].message.contains("extractor exploded"));
    assert_eq!(report.nodes, 1, "process survived and good work persisted");

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn extract_options_reach_extractor() {
    #[derive(Debug)]
    struct OptionsExtractor;

    impl Extractor for OptionsExtractor {
      fn name(&self) -> &str {
        "options"
      }

      fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
        if ctx.options.bool("options", "flag", false) {
          Ok(ExtractResult {
            nodes: vec![Node {
              id: "flag:on".into(),
              kind: "test".into(),
              name: Some("on".into()),
              path: None,
              line: None,
            }],
            edges: Vec::new(),
          })
        } else {
          anyhow::bail!("flag was not passed")
        }
      }
    }

    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &OptionsExtractor;
    let options = ExtractOptions::from_config(&ctxspan_config::ExtractorsConfig {
      options: std::collections::BTreeMap::from([(
        "options".to_owned(),
        std::collections::BTreeMap::from([(
          "flag".to_owned(),
          Some(ctxspan_config::OptionValue::Bool(true)),
        )]),
      )]),
      ..Default::default()
    });

    let report = run_with(&plan, &[extractor], &db, IndexOptions::default(), &options).unwrap();
    assert!(!report.partial);
    assert_eq!(report.nodes, 1);

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn failed_extractor_defers_file_hashes() {
    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let good: &dyn Extractor = &MockExtractor;
    let failing: &dyn Extractor = &FailingExtractor;

    let first = run_with(
      &plan,
      &[good, failing],
      &db,
      IndexOptions::default(),
      &ExtractOptions::default(),
    )
    .unwrap();
    assert!(first.partial);

    let retry = run_with(
      &plan,
      &[good, failing],
      &db,
      IndexOptions::default(),
      &ExtractOptions::default(),
    )
    .unwrap();
    assert!(
      retry.files_indexed > 0,
      "hashes must not advance after a failure; files_indexed={}",
      retry.files_indexed
    );

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn hash_advances_when_all_succeed() {
    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let good: &dyn Extractor = &MockExtractor;

    run_with(
      &plan,
      &[good],
      &db,
      IndexOptions::default(),
      &ExtractOptions::default(),
    )
    .unwrap();
    let second = run_with(
      &plan,
      &[good],
      &db,
      IndexOptions::default(),
      &ExtractOptions::default(),
    )
    .unwrap();
    assert_eq!(second.files_indexed, 0);
    assert!(!second.partial);

    let _ = fs::remove_dir_all(&root);
  }

  /// Mock extractor that concatenates per-file output; declared per-file
  /// independent so the shard adapter is exercised.
  #[derive(Debug)]
  struct ShardMock;

  impl Extractor for ShardMock {
    fn name(&self) -> &str {
      "shard-mock"
    }

    fn per_file_independent(&self) -> bool {
      true
    }

    fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
      let mut nodes = Vec::new();
      for file in &ctx.files {
        if file.extension().is_none_or(|ext| ext != "txt") {
          continue;
        }
        let path = normalize_path(file);
        nodes.push(Node {
          id: format!("file:{path}"),
          kind: "file".into(),
          name: None,
          path: Some(path),
          line: None,
        });
      }
      Ok(ExtractResult {
        nodes,
        edges: Vec::new(),
      })
    }
  }

  #[test]
  fn sharded_extractor_matches_sequential() {
    let root = temp_dir();
    let mut files = Vec::new();
    for i in 0..200 {
      let relative = format!("src/f{i}.txt");
      write(&root.join(&relative), &format!("content {i}"));
      files.push(PathBuf::from(relative));
    }
    let plan = IndexPlan {
      repo_root: root.clone(),
      files,
    };
    let extractor: &dyn Extractor = &ShardMock;
    let sequential = run(
      &plan,
      &[extractor],
      &root.join("seq.db"),
      IndexOptions::default(),
    )
    .unwrap();
    let parallel = run(
      &plan,
      &[extractor],
      &root.join("par.db"),
      IndexOptions {
        jobs: 8,
        ..IndexOptions::default()
      },
    )
    .unwrap();
    assert_eq!(sequential.nodes, parallel.nodes);
    assert_eq!(parallel.nodes, 200);

    let seq = GraphStore::open(&root.join("seq.db")).unwrap();
    let par = GraphStore::open(&root.join("par.db")).unwrap();
    let seq_ids: Vec<String> = seq.all_nodes().unwrap().into_iter().map(|n| n.id).collect();
    let par_ids: Vec<String> = par.all_nodes().unwrap().into_iter().map(|n| n.id).collect();
    assert_eq!(seq_ids, par_ids);

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn sharded_panic_reports_partial() {
    #[derive(Debug)]
    struct PanicShard;

    impl Extractor for PanicShard {
      fn name(&self) -> &str {
        "panic-shard"
      }

      fn per_file_independent(&self) -> bool {
        true
      }

      fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
        if ctx.files.iter().any(|f| f.ends_with("src/f120.txt")) {
          panic!("shard exploded");
        }
        Ok(ExtractResult::default())
      }
    }

    let root = temp_dir();
    let mut files = Vec::new();
    for i in 0..200 {
      let relative = format!("src/f{i}.txt");
      write(&root.join(&relative), &format!("content {i}"));
      files.push(PathBuf::from(relative));
    }
    let plan = IndexPlan {
      repo_root: root.clone(),
      files,
    };
    let extractor: &dyn Extractor = &PanicShard;
    let report = run(
      &plan,
      &[extractor],
      &root.join("graph.db"),
      IndexOptions {
        jobs: 4,
        ..IndexOptions::default()
      },
    )
    .unwrap();
    assert!(report.partial);
    assert_eq!(report.failures.len(), 1);
    assert!(report.failures[0].panicked);
    assert!(report.failures[0].message.contains("shard exploded"));

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn sharded_duplicate_keeps_first_occurrence() {
    #[derive(Debug)]
    struct DupShard;

    impl Extractor for DupShard {
      fn name(&self) -> &str {
        "dup-shard"
      }

      fn per_file_independent(&self) -> bool {
        true
      }

      fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
        let mut nodes = Vec::new();
        for file in &ctx.files {
          let name = file.file_name().unwrap().to_string_lossy().to_string();
          let line = match name.as_str() {
            "f0.txt" => 1,
            "f100.txt" => 2,
            _ => continue,
          };
          if !nodes.iter().any(|n: &Node| n.id == "dup:shared") {
            nodes.push(Node {
              id: "dup:shared".into(),
              kind: "test".into(),
              name: Some("shared".into()),
              path: Some(name),
              line: Some(line),
            });
          }
        }
        Ok(ExtractResult {
          nodes,
          edges: Vec::new(),
        })
      }
    }

    let root = temp_dir();
    let mut files = Vec::new();
    for i in 0..200 {
      let relative = format!("src/f{i}.txt");
      write(&root.join(&relative), &format!("content {i}"));
      files.push(PathBuf::from(relative));
    }
    let plan = IndexPlan {
      repo_root: root.clone(),
      files,
    };
    let extractor: &dyn Extractor = &DupShard;
    for (name, jobs) in [("seq.db", 1), ("par.db", 8)] {
      run(
        &plan,
        &[extractor],
        &root.join(name),
        IndexOptions {
          jobs,
          ..IndexOptions::default()
        },
      )
      .unwrap();
    }
    let seq = GraphStore::open(&root.join("seq.db"))
      .unwrap()
      .get_node("dup:shared")
      .unwrap()
      .expect("node");
    let par = GraphStore::open(&root.join("par.db"))
      .unwrap()
      .get_node("dup:shared")
      .unwrap()
      .expect("node");
    assert_eq!(seq, par, "jobs must not change first-wins dedupe");
    assert_eq!(seq.line, Some(1));
    assert_eq!(seq.path.as_deref(), Some("f0.txt"));

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn timings_are_recorded_and_serialized() {
    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;
    let report = run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    assert_eq!(report.timings.jobs, 1);
    assert_eq!(report.timings.extractors.len(), 1);
    assert_eq!(report.timings.extractors[0].name, "mock");
    let store = GraphStore::open(&db).unwrap();
    let stored = store.last_index_timings().unwrap().expect("last_index");
    assert_eq!(stored.extractors[0].name, "mock");
    assert_eq!(stored.jobs, 1);

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn noop_keeps_last_index_extractors() {
    let root = temp_dir();
    let plan = single_file_plan(&root);
    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;
    let first = run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    assert_eq!(first.mode, IndexMode::Full);
    let before = GraphStore::open(&db)
      .unwrap()
      .last_index_timings()
      .unwrap()
      .expect("last_index after full run");
    assert_eq!(before.extractors.len(), 1);

    let second = run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    assert_eq!(second.mode, IndexMode::Noop);
    let after = GraphStore::open(&db)
      .unwrap()
      .last_index_timings()
      .unwrap()
      .expect("last_index after noop run");
    assert_eq!(
      after.extractors, before.extractors,
      "noop must not wipe the last real extractor breakdown"
    );

    let _ = fs::remove_dir_all(&root);
  }

  #[test]
  fn incremental_order_is_sorted() {
    let root = temp_dir();
    let mut files = Vec::new();
    for name in ["z.txt", "a.txt", "m.txt"] {
      write(&root.join(format!("src/{name}")), name);
      files.push(PathBuf::from(format!("src/{name}")));
    }
    let plan = IndexPlan {
      repo_root: root.clone(),
      files,
    };
    let db = root.join("graph.db");
    let extractor: &dyn Extractor = &MockExtractor;
    run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    write(&root.join("src/m.txt"), "changed");
    let report = run(&plan, &[extractor], &db, IndexOptions::default()).unwrap();
    assert_eq!(report.files_indexed, 1);
    let nodes = GraphStore::open(&db).unwrap().all_nodes().unwrap();
    let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "mock emits nodes in ctx.files order");

    let _ = fs::remove_dir_all(&root);
  }
}
