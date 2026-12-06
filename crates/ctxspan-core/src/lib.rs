pub mod discover;
pub mod explain;
pub mod extractor;
pub mod golden;
pub mod graph;
pub mod hash;
pub mod impact;
pub mod indexer;
pub mod memory;
pub mod multi;
pub mod parallel;
pub mod progress;
pub mod query;
pub mod scan;
pub mod session;
pub mod span;
pub mod store;
pub mod test_paths;
pub mod workspace;

/// Hash of every `ctxspan*/src/**/*.rs` file, from `build.rs`.
///
/// The indexer stores it in `graph.db`; when a new binary has a different
/// value it rebuilds the whole graph, because unchanged files may still
/// produce different nodes/edges after an extractor change.
pub const EXTRACTOR_FINGERPRINT: &str = env!("CTXSPAN_EXTRACTOR_FP");

pub use ctxspan_config::{ExtractOptions, ExtractorsConfig, OptionValue};
pub use discover::{rust_files, sql_files, typescript_files};
pub use explain::{ExplainEdge, ExplainResponse, ExtractorNote};
pub use extractor::{ExtractContext, ExtractResult, Extractor};
pub use golden::{CheckReport, GoldenGraph};
pub use graph::{line_number, Edge, Node};
pub use impact::{
  impact_with_memory, ImpactChecklistItem, ImpactFile, ImpactQuery, ImpactResponse, ImpactSeverity,
  ImpactSummary, ImpactTarget, ImpactUnlinked, SeverityCounts, DEFAULT_CHECKLIST_LIMIT,
  DEFAULT_IMPACT_DEPTH, IMPACT_ADVISORY, IMPACT_SCHEMA, LOW_CONFIDENCE_THRESHOLD,
  MAX_IMPACT_CANDIDATES, MAX_IMPACT_LIMIT,
};
pub use indexer::{
  extract, plan, plan_hashes, run, run_with, run_with_progress, ExtractorFailure, ExtractorTiming,
  IndexMode, IndexOptions, IndexPlan, IndexReport, IndexTimings,
};
pub use memory::{
  effective_path_kinds, MemoryGraph, PathDirection, DEFAULT_BLAST_RADIUS_DEPTH,
  DEFAULT_NEIGHBORS_DEPTH, DEFAULT_ROUTE_TO_DATA_DEPTH, MAX_NEIGHBORS_DEPTH,
};
pub use multi::{GraphMeta, MultiGraph, WorkspaceQuery};
pub use parallel::{effective_jobs, map_files_ordered, MAX_JOBS};
pub use progress::{ProgressSnapshot, ProgressState};
pub use query::{
  FindMode, GraphQuery, PathResponse, DEFAULT_LIMIT, DEFAULT_PATH_HOPS, DEFAULT_PATH_NODES,
  MAX_PATH_HOPS,
};
pub use scan::{find_ascii_ignore_case, strip_ascii_ignore_case};
pub use session::GraphSession;
pub use span::{
  extract_anchors, SpanResponse, DEFAULT_SPAN_BUDGET, MAX_SPAN_ANCHORS, MAX_SPAN_BUDGET,
};
pub use store::GraphStore;
pub use workspace::{
  build_artifact, build_candidates, candidate_set, check_artifact, config_hash, head_commit,
  now_seconds, repo_stamp, resolve_links, ArtifactCheck, CandidateNode, CandidateSet, CrossLink,
  IgnoredLink, LinkEndpoint, LinkIndex, LinkSite, LinkStatus, LinkWarning, RepoStamp,
  ResolvedLinks, WorkspaceArtifact, WorkspaceSummary, MAX_CROSS_LINK_HOPS, MAX_CROSS_STARTS,
  STALE_LINK_SECONDS, WORKSPACE_SCHEMA, WORKSPACE_VERSION,
};
