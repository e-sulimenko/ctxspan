#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use ctxspan_core::GraphStore;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn init(work: &Path) {
  ctxspan_cmd(work)
    .args(["init", "--force"])
    .assert()
    .success();
}

fn index(work: &Path, target: &Path, jobs: usize, extra: &[&str]) {
  let jobs = jobs.to_string();
  let mut cmd = ctxspan_cmd(work);
  cmd
    .arg("index")
    .arg(target)
    .args(["--jobs", jobs.as_str()])
    .args(extra);
  cmd.assert().success();
}

/// Canonical graph dump: every field of every node/edge, sorted by id / triple.
fn dump(work: &Path) -> String {
  let store = GraphStore::open(&work.join(".ctxspan/graph.db")).expect("open graph");
  let mut nodes = store.all_nodes().expect("nodes");
  nodes.sort_by(|a, b| a.id.cmp(&b.id));
  let mut edges = store.all_edges().expect("edges");
  edges.sort_by(|a, b| {
    (a.src.as_str(), a.dst.as_str(), a.kind.as_str()).cmp(&(
      b.src.as_str(),
      b.dst.as_str(),
      b.kind.as_str(),
    ))
  });
  let mut out = String::new();
  for node in &nodes {
    out.push_str(&format!("{node:?}\n"));
  }
  for edge in &edges {
    out.push_str(&format!("{edge:?}\n"));
  }
  out
}

fn synthetic_repo(work: &Path, count: usize) {
  fs::create_dir_all(work.join("src")).unwrap();
  for i in 0..count {
    let body = format!(
      "import {{ db }} from \"./db\";\n\
       export interface Item{i} {{ id: number }}\n\
       export class Service{i} {{\n\
         load{i}(id: number) {{ return db.query(\"SELECT * FROM items WHERE id = $1\", [id]); }}\n\
         create{i}() {{ return this.load{i}(1); }}\n\
       }}\n\
       export function handler{i}() {{ return new Service{i}().create{i}(); }}\n"
    );
    fs::write(work.join(format!("src/file{i}.ts")), body).unwrap();
  }
  fs::write(
    work.join("src/db.ts"),
    "export const db = { query: (_sql: string, _params: unknown[]) => [] };\n",
  )
  .unwrap();
}

fn compare_jobs(prefix: &str, target: &Path, jobs: &[usize]) -> Vec<String> {
  let mut dumps = Vec::new();
  for job in jobs {
    let work = isolated_work_dir(&format!("{prefix}-j{job}"));
    init(&work);
    index(&work, target, *job, &[]);
    dumps.push(dump(&work));
    cleanup_work_dir(&work);
  }
  for pair in dumps.windows(2) {
    assert_eq!(pair[0], pair[1], "{prefix}: jobs changed the graph");
  }
  dumps
}

#[test]
fn jobs_invariance_full_fixtures() {
  let workspace = repo_root();
  for (name, jobs) in [
    ("fullstack-slice", vec![1usize, 2, 4, 8]),
    ("data-slice", vec![1, 8]),
    ("v0.9-usage", vec![1, 8]),
    ("v0.10.1-graphql-roots", vec![1, 4]),
    ("v0.10.2-graphql-nested", vec![1, 4]),
    ("v0.10.2-gql-crud", vec![1, 4]),
  ] {
    let target = workspace.join("fixtures").join(name);
    compare_jobs(&format!("jobs-{name}"), &target, &jobs);
  }
}

#[test]
fn jobs_invariance_synthetic_parallel_path() {
  // 81 files: above the parallel threshold, so shard adapter + parallel
  // parse/extract actually run.
  let work = isolated_work_dir("jobs-synth");
  synthetic_repo(&work, 80);
  let dumps = compare_jobs("jobs-synth", &work, &[1, 2, 4, 8]);
  assert!(
    dumps[0].contains("fn:src/file0.ts#handler0"),
    "graph has symbols"
  );
  cleanup_work_dir(&work);
}

#[test]
fn jobs_invariance_repeat() {
  let work = isolated_work_dir("jobs-repeat");
  synthetic_repo(&work, 80);
  let mut dumps = Vec::new();
  for _ in 0..3 {
    let child = isolated_work_dir("jobs-repeat-child");
    init(&child);
    index(&child, &work, 8, &[]);
    dumps.push(dump(&child));
    cleanup_work_dir(&child);
  }
  for pair in dumps.windows(2) {
    assert_eq!(pair[0], pair[1], "repeated jobs=8 runs differ");
  }
  cleanup_work_dir(&work);
}

#[test]
fn jobs_invariance_incremental() {
  let base = isolated_work_dir("jobs-inc-base");
  synthetic_repo(&base, 80);

  let a = isolated_work_dir("jobs-inc-a");
  let b = isolated_work_dir("jobs-inc-b");
  init(&a);
  init(&b);
  index(&a, &base, 1, &[]);
  index(&b, &base, 8, &[]);

  for file in ["src/file7.ts", "src/file42.ts"] {
    let path = base.join(file);
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("\nexport const changed = 1;\n");
    fs::write(&path, text).unwrap();
  }

  index(&a, &base, 1, &[]);
  index(&b, &base, 8, &[]);
  assert_eq!(dump(&a), dump(&b), "incremental jobs=1 vs jobs=8 differ");

  // The changed files still import the unchanged `src/db`; the IMPORTS edge
  // must survive the incremental re-extract (full-vs-incremental drift).
  let store = GraphStore::open(&a.join(".ctxspan/graph.db")).expect("open graph");
  let edges = store.all_edges().expect("edges");
  assert!(
    edges.iter().any(|edge| {
      edge.src == "mod:src/file7" && edge.dst == "mod:src/db" && edge.kind == "IMPORTS"
    }),
    "incremental run lost the IMPORTS edge to the unchanged module"
  );
  drop(store);

  // Incremental must equal a full rebuild of the same edited tree, not just
  // agree between job counts.
  let full = isolated_work_dir("jobs-inc-full");
  init(&full);
  index(&full, &base, 4, &[]);
  assert_eq!(
    dump(&a),
    dump(&full),
    "incremental differs from full rebuild"
  );

  cleanup_work_dir(&a);
  cleanup_work_dir(&b);
  cleanup_work_dir(&full);
  cleanup_work_dir(&base);
}

#[test]
fn jobs_invariance_force() {
  let base = isolated_work_dir("jobs-force-base");
  synthetic_repo(&base, 80);
  let dumps = compare_jobs("jobs-force", &base, &[1, 8]);
  assert!(!dumps[0].is_empty());
  cleanup_work_dir(&base);
}

#[test]
fn jobs_8_matches_golden() {
  let workspace = repo_root();
  for (fixture, golden) in [
    ("rust-mini", "v0.1-rust.json"),
    ("fullstack-slice", "v0.3-fullstack.json"),
    ("v0.5-prisma", "v0.5-prisma.json"),
    ("v0.9-usage", "v0.9-usage.json"),
  ] {
    let work = isolated_work_dir("jobs-golden");
    init(&work);
    index(&work, &workspace.join("fixtures").join(fixture), 8, &[]);
    ctxspan_cmd(&work)
      .args([
        "check",
        workspace
          .join("fixtures/golden")
          .join(golden)
          .to_str()
          .unwrap(),
      ])
      .assert()
      .success();
    cleanup_work_dir(&work);
  }
}

#[test]
fn json_report_schema_and_quiet() {
  let workspace = repo_root();
  let work = isolated_work_dir("index-json");
  init(&work);
  let fixture = workspace.join("fixtures/fullstack-slice");

  let output = ctxspan_cmd(&work)
    .arg("index")
    .arg(&fixture)
    .args(["--json", "--jobs", "4"])
    .output()
    .unwrap();
  assert!(output.status.success());
  let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("one JSON object");
  assert_eq!(json["schema"], "ctxspan.index.v1");
  assert_eq!(json["mode"], "full");
  assert_eq!(json["jobs"], 4);
  assert_eq!(json["partial"], false);
  for key in [
    "discover_ms",
    "hash_ms",
    "load_ms",
    "extract_ms",
    "write_ms",
    "total_ms",
  ] {
    assert!(json["phases"][key].is_number(), "missing phase {key}");
  }
  assert!(json["extractors"].as_array().is_some_and(|a| !a.is_empty()));
  assert!(json["failures"].as_array().is_some());

  // Second run is a no-op; --quiet leaves both streams empty (no Created
  // notice because .ctxspan already exists).
  let output = ctxspan_cmd(&work)
    .arg("index")
    .arg(&fixture)
    .args(["--json", "--quiet"])
    .output()
    .unwrap();
  assert!(output.status.success());
  assert!(output.stderr.is_empty(), "stderr: {:?}", output.stderr);
  let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
  assert_eq!(json["mode"], "noop");

  let output = ctxspan_cmd(&work)
    .arg("index")
    .arg(&fixture)
    .arg("--quiet")
    .output()
    .unwrap();
  assert!(output.status.success());
  assert!(output.stdout.is_empty());
  assert!(output.stderr.is_empty());

  cleanup_work_dir(&work);
}

#[test]
fn timings_go_to_stderr_and_stats_store_last_index() {
  let workspace = repo_root();
  let work = isolated_work_dir("index-timings");
  init(&work);
  let fixture = workspace.join("fixtures/fullstack-slice");

  let output = ctxspan_cmd(&work)
    .arg("index")
    .arg(&fixture)
    .args(["--timings", "--jobs", "2"])
    .output()
    .unwrap();
  assert!(output.status.success());
  let stdout = String::from_utf8_lossy(&output.stdout);
  assert!(stdout.contains("Indexed"), "{stdout}");
  assert!(
    !stdout.lines().any(|line| line.starts_with("timings ")),
    "{stdout}"
  );
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(stderr.contains("timings  discover"), "{stderr}");
  assert!(stderr.contains("extractor"), "{stderr}");
  assert!(stderr.contains("typescript-core"), "{stderr}");

  let stats = ctxspan_cmd(&work).arg("stats").output().unwrap();
  assert!(stats.status.success());
  let value: serde_json::Value = serde_json::from_slice(&stats.stdout).unwrap();
  assert_eq!(value["last_index"]["jobs"], 2);
  assert!(value["last_index"]["discover_ms"].is_number());
  assert!(value["last_index"]["total_ms"].is_number());
  assert!(value["last_index"]["extractors"].is_array());

  cleanup_work_dir(&work);
}

#[test]
fn cwd_relative_index_still_writes_one_summary_line() {
  let work = isolated_work_dir("index-rel");
  synthetic_repo(&work, 40);
  init(&work);
  let output = ctxspan_cmd(&work)
    .args(["index", ".", "--jobs", "4"])
    .output()
    .unwrap();
  assert!(output.status.success());
  let stdout = String::from_utf8_lossy(&output.stdout);
  assert_eq!(stdout.lines().count(), 1, "{stdout:?}");
  assert!(stdout.starts_with("Indexed 41 files"), "{stdout:?}");
  assert!(output.stderr.is_empty());
  cleanup_work_dir(&work);
}
