//! v0.10-field: Prisma/TypeORM client arguments → READS/WRITES on `column:`.
//!
//! Table-level edges stay exactly as v0.5; field edges are additive. Dynamic
//! keys (`select: fields`, `{ ...dto }`, `{ [key]: 1 }`, `undefined`, unknown
//! fields) must not invent a column edge.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use ctxspan_core::GraphStore;

use common::{cleanup_work_dir, ctxspan_cmd, isolated_work_dir, repo_root};

fn fixture() -> PathBuf {
  repo_root().join("fixtures/v0.10-field")
}

fn copy_dir(src: &Path, dst: &Path) {
  fs::create_dir_all(dst).unwrap();
  for entry in fs::read_dir(src).unwrap() {
    let entry = entry.unwrap();
    let name = entry.file_name();
    if name == ".ctxspan" || name == "node_modules" {
      continue;
    }
    let from = entry.path();
    let to = dst.join(&name);
    if entry.file_type().unwrap().is_dir() {
      copy_dir(&from, &to);
    } else {
      fs::copy(&from, &to).unwrap();
    }
  }
}

/// Fixture copied into an isolated repo, `init` + `index .`.
fn field_work(prefix: &str) -> PathBuf {
  let work = isolated_work_dir(prefix);
  copy_dir(&fixture(), &work);
  ctxspan_cmd(&work)
    .args(["init", "--force"])
    .assert()
    .success();
  ctxspan_cmd(&work).args(["index", "."]).assert().success();
  work
}

fn store(work: &Path) -> GraphStore {
  GraphStore::open(&work.join(".ctxspan/graph.db")).unwrap()
}

fn json_output(work: &Path, args: &[&str]) -> serde_json::Value {
  let output = ctxspan_cmd(work).args(args).output().expect("run ctxspan");
  assert!(
    output.status.success(),
    "ctxspan {args:?} failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  serde_json::from_slice(&output.stdout).expect("json output")
}

#[test]
fn index_v10_field_column_edges() {
  let work = field_work("v10-field-index");
  let store = store(&work);

  let confidence = store
    .get_edge(
      "fn:src/users.prisma.ts#listEmails",
      "column:public.users.email_address",
      "READS",
    )
    .unwrap()
    .expect("Prisma select email -> email_address");
  assert!((confidence - 0.85).abs() < 0.001, "{confidence}");

  let confidence = store
    .get_edge(
      "fn:src/users.prisma.ts#createUser",
      "column:public.users.name",
      "WRITES",
    )
    .unwrap()
    .expect("Prisma create name");
  assert!((confidence - 0.85).abs() < 0.001, "{confidence}");

  let confidence = store
    .get_edge(
      "fn:src/user.typeorm.ts#UserService.emails",
      "column:public.users.email_address",
      "READS",
    )
    .unwrap()
    .expect("TypeORM select email -> email_address");
  assert!((confidence - 0.85).abs() < 0.001, "{confidence}");

  // `email` is a client name, not a column: no node is invented for it.
  assert!(store
    .get_node("column:public.users.email")
    .unwrap()
    .is_none());

  // `@default("active") @map("status_col")`: the default literal is not a column.
  assert!(store
    .get_node("column:public.users.status_col")
    .unwrap()
    .is_some());
  assert!(store
    .get_node("column:public.users.active")
    .unwrap()
    .is_none());
  let confidence = store
    .get_edge(
      "fn:src/users.prisma.ts#listStatus",
      "column:public.users.status_col",
      "READS",
    )
    .unwrap()
    .expect("select status -> status_col, not the @default literal");
  assert!((confidence - 0.85).abs() < 0.001, "{confidence}");

  cleanup_work_dir(&work);
}

#[test]
fn table_edges_unchanged() {
  let work = field_work("v10-field-tables");
  let store = store(&work);

  let reads = store
    .edges_out("fn:src/users.prisma.ts#listEmails", "READS")
    .unwrap();
  let (edge, _) = reads
    .iter()
    .find(|(edge, _)| edge.dst == "table:public.users")
    .expect("table READS");
  assert!(
    (edge.confidence - 0.80).abs() < 0.001,
    "{}",
    edge.confidence
  );

  let writes = store
    .edges_out("fn:src/users.prisma.ts#createUser", "WRITES")
    .unwrap();
  let (edge, _) = writes
    .iter()
    .find(|(edge, _)| edge.dst == "table:public.users")
    .expect("table WRITES");
  assert!(
    (edge.confidence - 0.85).abs() < 0.001,
    "{}",
    edge.confidence
  );

  cleanup_work_dir(&work);
}

#[test]
fn negatives_have_no_column_edges() {
  let work = field_work("v10-field-negatives");
  let store = store(&work);

  let negatives = [
    "dynamicSelect",
    "spreadData",
    "computedKey",
    "unknownField",
    "undefinedEmail",
    "dynamicData",
  ];
  let mut checked = 0;
  for name in negatives {
    let id = format!("fn:src/users.prisma.ts#{name}");
    for kind in ["READS", "WRITES"] {
      for (edge, _) in store.edges_out(&id, kind).unwrap() {
        checked += 1;
        assert!(
          edge.dst.starts_with("table:"),
          "{id}: unexpected {kind} edge to {}",
          edge.dst
        );
      }
    }
  }
  // Each negative still emits its table edge; the test is not vacuous.
  assert!(checked >= 6, "only {checked} table edges checked");

  cleanup_work_dir(&work);
}

#[test]
fn impact_files_reports_column() {
  let work = field_work("v10-field-impact");

  let json = json_output(
    &work,
    &[
      "impact",
      "--files",
      "src/users.prisma.ts",
      "--format",
      "json",
    ],
  );
  let affected = json["affected"].as_array().expect("affected");
  let ids: Vec<&str> = affected
    .iter()
    .map(|item| item["node"]["id"].as_str().expect("id"))
    .collect();

  for expected in [
    "column:public.users.email_address",
    "column:public.users.name",
  ] {
    assert!(ids.contains(&expected), "{expected} missing: {ids:?}");
    let item = affected
      .iter()
      .find(|item| item["node"]["id"] == expected)
      .unwrap();
    assert_eq!(item["distance"], 1, "{expected}");
    assert_eq!(item["direction"], "effect", "{expected}");
  }

  assert!(json["summary"]["columns"].as_u64().unwrap() >= 2);
  assert_eq!(
    json["summary"]["affected_nodes"].as_u64().unwrap() as usize,
    affected.len()
  );

  cleanup_work_dir(&work);
}

#[test]
fn blast_radius_from_column() {
  let work = field_work("v10-field-blast");

  ctxspan_cmd(&work)
    .args(["blast-radius", "column:public.users.email_address"])
    .assert()
    .success()
    .stdout(predicates::str::contains("listEmails"))
    .stdout(predicates::str::contains("createUser"))
    .stdout(predicates::str::contains("UserService.emails"));

  cleanup_work_dir(&work);
}

#[test]
fn column_without_readers_is_unlinked() {
  // `coverage` has no column-hole counter (core `coverage_holes` covers
  // route/table/ch_table/collection/gql only). The real signal for a column
  // nobody touches is `blast-radius`: status + partial + the unlinked note.
  let work = field_work("v10-field-unlinked");

  let json = json_output(
    &work,
    &["blast-radius", "column:public.users.role", "--depth", "1"],
  );
  assert_eq!(json["status"], "unlinked");
  assert_eq!(json["partial"], true);
  assert!(
    json["unlinked"]
      .as_str()
      .unwrap_or_default()
      .contains("no static READS or WRITES"),
    "{json}"
  );
  assert!(json["edges"].as_array().unwrap().is_empty());

  cleanup_work_dir(&work);
}
