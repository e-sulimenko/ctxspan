mod calls;
mod heritage;
mod http_client;
mod ids;
mod imports;
mod parse;
mod routes;
mod symbols;
mod tsconfig;

pub use http_client::HttpClientExtractor;

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};

use crate::calls::{extract_calls, CallIndex};
use crate::heritage::extract_heritage;
use crate::ids::{file_id, mod_id_from_file_path};
use crate::imports::extract_imports;
use crate::parse::parse_source;
use crate::symbols::{extract_symbols, CONFIDENCE};
use crate::tsconfig::TsconfigIndex;

#[derive(Debug, Default, Clone, Copy)]
pub struct TypeScriptExtractor;

impl Extractor for TypeScriptExtractor {
  fn name(&self) -> &str {
    "typescript-core"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path))
      .cloned()
      .collect()
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let ts_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_ts_file(relative))
      .cloned()
      .collect();

    // Phase 1 — files, modules, symbols. Independent per file; parsed in
    // parallel and concatenated in plan order.
    let phase1 = ctx.map_files(&ts_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let absolute = absolute
        .canonicalize()
        .with_context(|| format!("resolve {}", absolute.display()))?;
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;

      let file_node_id = file_id(relative);
      let mod_node_id = mod_id_from_file_path(&file_path);

      let mut nodes = Vec::new();
      let mut edges = Vec::new();
      push_node(
        &mut nodes,
        Node {
          id: file_node_id.clone(),
          kind: "file".to_owned(),
          name: relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
          path: Some(file_path.clone()),

          line: None,
        },
      );
      push_node(
        &mut nodes,
        Node {
          id: mod_node_id.clone(),
          kind: "mod".to_owned(),
          name: relative
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned()),
          path: Some(file_path.clone()),

          line: None,
        },
      );
      push_edge(
        &mut edges,
        Edge::new(file_node_id, mod_node_id.clone(), "DEFINES", CONFIDENCE),
      );

      let symbols = extract_symbols(&source, &tree, &file_path, &mod_node_id);
      for node in symbols.nodes {
        push_node(&mut nodes, node);
      }
      for edge in symbols.edges {
        push_edge(&mut edges, edge);
      }
      Ok((nodes, edges))
    })?;

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (part_nodes, part_edges) in phase1 {
      for node in part_nodes {
        push_node(&mut nodes, node);
      }
      for edge in part_edges {
        push_edge(&mut edges, edge);
      }
    }

    let known_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .map(|n| n.id.clone())
      .chain(nodes.iter().map(|n| n.id.clone()))
      .collect();

    // Full plan: an incremental run narrows `ctx.files` to changed files, but
    // imports must still resolve modules that were not re-extracted.
    let indexed_files: Vec<_> = ctx.all_files.clone();
    let tsconfig = TsconfigIndex::new(repo_root.clone());
    // Only the first phase advances progress; phases 2–3 re-read the same files.
    let quiet_ctx = ctx.clone().with_progress(None);

    // Phase 2 — heritage and imports against `known_ids` from phase 1.
    let phase2 = quiet_ctx.map_files(&ts_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let absolute = absolute
        .canonicalize()
        .with_context(|| format!("resolve {}", absolute.display()))?;
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;

      let mut nodes = Vec::new();
      let mut edges = Vec::new();
      for edge in extract_heritage(&source, &tree, &file_path, &known_ids) {
        push_edge(&mut edges, edge);
      }

      let mod_node_id = mod_id_from_file_path(&file_path);
      let imports = extract_imports(
        &source,
        &tree,
        &file_path,
        &mod_node_id,
        &known_ids,
        &indexed_files,
        &tsconfig,
      );
      for node in imports.nodes {
        push_node(&mut nodes, node);
      }
      for edge in imports.edges {
        push_edge(&mut edges, edge);
      }
      Ok((nodes, edges))
    })?;

    for (part_nodes, part_edges) in phase2 {
      for node in part_nodes {
        push_node(&mut nodes, node);
      }
      for edge in part_edges {
        push_edge(&mut edges, edge);
      }
    }

    let call_nodes: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .cloned()
      .chain(nodes.iter().cloned())
      .collect();
    let call_edges: Vec<Edge> = ctx
      .seed_edges
      .iter()
      .cloned()
      .chain(edges.iter().cloned())
      .collect();
    let call_index = CallIndex::build(&call_nodes, &call_edges);

    // Phase 3 — CALLS against the full call index.
    let phase3 = quiet_ctx.map_files(&ts_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let absolute = absolute
        .canonicalize()
        .with_context(|| format!("resolve {}", absolute.display()))?;
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      let mod_node_id = mod_id_from_file_path(&file_path);

      let mut part = Vec::new();
      for edge in extract_calls(&source, &tree, &file_path, &mod_node_id, &call_index) {
        push_edge(&mut part, edge);
      }
      Ok(part)
    })?;

    for part in phase3 {
      for edge in part {
        push_edge(&mut edges, edge);
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn is_ts_file(path: &std::path::Path) -> bool {
  matches!(
    path.extension().and_then(|e| e.to_str()),
    Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs")
  )
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if !nodes.iter().any(|n| n.id == node.id) {
    nodes.push(node);
  }
}

fn push_edge(edges: &mut Vec<Edge>, edge: Edge) {
  if !edges
    .iter()
    .any(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
  {
    edges.push(edge);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;
  use std::path::{Path, PathBuf};

  fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
  }

  fn extract_repo(files: &[(&str, &str)]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-ts-extract-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    for (rel, content) in files {
      write(&tmp.join(rel), content);
    }
    let ctx = ExtractContext::new(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
    );
    let result = TypeScriptExtractor.extract(&ctx).unwrap();
    let _ = fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn single_file_function() {
    let result = extract_repo(&[("src/api/users.ts", "export function createUser() {}")]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/api/users.ts#createUser"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "DEFINES"
        && e.src == "mod:src/api/users"
        && e.dst == "fn:src/api/users.ts#createUser"
    }));
  }

  #[test]
  fn cjs_exports_assignment_is_fn() {
    let result = extract_repo(&[(
      "controllers/home.js",
      "exports.index = (req, res) => { res.end(); };\n",
    )]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:controllers/home.js#index"));
  }

  #[test]
  fn calls_this_field_cjs_barrel_factory() {
    let result = extract_repo(&[
      (
        "src/clients/auth-client.ts",
        "export class AuthServiceClient { updateUser() { return {}; } }",
      ),
      (
        "src/clients/other.ts",
        "export class UsersContract { updateUser() { return {}; } }",
      ),
      (
        "src/clients/create-auth.ts",
        "import { AuthServiceClient } from './auth-client';\nexport function createAuthServiceClient() { return new AuthServiceClient(); }",
      ),
      (
        "src/clients/index.ts",
        "export * from './create-auth';",
      ),
      (
        "src/user-service.js",
        "const {createAuthServiceClient} = require('./clients');\nclass UserService {\n  constructor(ctx = {}) { this._authServiceClient = createAuthServiceClient(ctx.logger); }\n  merge(data) { return this._authServiceClient.updateUser(data); }\n}",
      ),
    ]);
    assert!(
      result.edges.iter().any(|e| {
        e.kind == "CALLS"
          && e.src == "fn:src/user-service.js#UserService.merge"
          && e.dst == "fn:src/clients/auth-client.ts#AuthServiceClient.updateUser"
      }),
      "{:?}",
      result
        .edges
        .iter()
        .filter(|e| e.kind == "CALLS")
        .map(|e| format!("{} -> {}", e.src, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn calls_this_field_assigned_from_factory() {
    let result = extract_repo(&[
      (
        "src/services/auth-client.ts",
        "export class AuthServiceClient { getAccounts() { return []; } }",
      ),
      (
        "src/services/create-auth.ts",
        "import { AuthServiceClient } from './auth-client';\nexport function createAuthServiceClient() { return new AuthServiceClient(); }",
      ),
      (
        "src/services/account.ts",
        "import { createAuthServiceClient } from './create-auth';\nexport class AccountService {\n  constructor() { this._authServiceClient = createAuthServiceClient(); }\n  list() { return this._authServiceClient.getAccounts(); }\n}",
      ),
    ]);
    assert!(
      result.edges.iter().any(|e| {
        e.kind == "CALLS"
          && e.src == "fn:src/services/account.ts#AccountService.list"
          && e.dst == "fn:src/services/auth-client.ts#AuthServiceClient.getAccounts"
      }),
      "{:?}",
      result
        .edges
        .iter()
        .filter(|e| e.kind == "CALLS")
        .map(|e| format!("{} -> {}", e.src, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn calls_resolve_through_barrel_reexport() {
    let result = extract_repo(&[
      (
        "src/routes/controller.ts",
        "import { runJob, unrelated } from '../jobs';\nexport const handler = async () => { await runJob(true); unrelated(); };",
      ),
      (
        "src/jobs/index.ts",
        "export { runJob } from './run-job';\nexport * from './other';",
      ),
      (
        "src/jobs/run-job.ts",
        "export function runJob(now: boolean) { return now; }",
      ),
      (
        "src/jobs/other.ts",
        "export function unrelated() {}",
      ),
    ]);
    assert!(
      result.edges.iter().any(|e| {
        e.kind == "CALLS"
          && e.src == "fn:src/routes/controller.ts#handler"
          && e.dst == "fn:src/jobs/run-job.ts#runJob"
      }),
      "{:?}",
      result
        .edges
        .iter()
        .filter(|e| e.kind == "CALLS")
        .collect::<Vec<_>>()
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS"
        && e.src == "mod:src/jobs/index"
        && e.dst == "fn:src/jobs/run-job.ts#runJob"
    }));
    // `export * from './other'` re-exports the named fn too.
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:src/routes/controller.ts#handler"
        && e.dst == "fn:src/jobs/other.ts#unrelated"
    }));
  }

  #[test]
  fn imports_between_modules() {
    let result = extract_repo(&[
      (
        "src/api/users.ts",
        "import { helper } from './util';\nexport function createUser() {}",
      ),
      ("src/api/util.ts", "export function helper() {}"),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS" && e.src == "mod:src/api/users" && e.dst == "mod:src/api/util"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS" && e.src == "mod:src/api/users" && e.dst == "fn:src/api/util.ts#helper"
    }));
  }

  #[test]
  fn cjs_require_between_modules() {
    let result = extract_repo(&[
      (
        "src/crud.js",
        "const {getServiceForModel} = require('./factory');\nclass CrudService {}\nmodule.exports = CrudService;\n",
      ),
      (
        "src/factory.js",
        "function getServiceForModel(name) { return name; }\nmodule.exports = {getServiceForModel};\n",
      ),
    ]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/crud" && e.dst == "mod:src/factory" }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS"
        && e.src == "mod:src/crud"
        && e.dst == "fn:src/factory.js#getServiceForModel"
    }));
  }

  #[test]
  fn calls_from_arrow_const_and_this_method() {
    let result = extract_repo(&[(
      "src/job.js",
      "class Job {\n  run() { this.stop(); }\n  stop() {}\n}\nconst handler = async () => { helper(); };\nfunction helper() {}\n",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/job.js#Job.run" && e.dst == "fn:src/job.js#Job.stop"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/job.js#handler" && e.dst == "fn:src/job.js#helper"
    }));
  }

  #[test]
  fn exported_object_shorthand_methods_become_functions() {
    // Express controllers: `module.exports = { async getConfig(req, res) {} }`.
    // Without these `fn` nodes the route extractor cannot attach HANDLES.
    let result = extract_repo(&[(
      "src/ads.controller.js",
      "module.exports = {\n  async getConfig(req, res) {}\n  done(req, res) {}\n};\n",
    )]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/ads.controller.js#getConfig"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/ads.controller.js#done"));
  }

  #[test]
  fn exported_const_object_methods_are_qualified() {
    // `export const systemSettingsController = { async getSystemSettings() {} }`
    // imported by a route as `systemSettingsController.getSystemSettings`.
    let result = extract_repo(&[(
      "src/system-settings.controller.ts",
      "export const systemSettingsController = {\n  async getSystemSettings(req: any) {}\n};\n",
    )]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id
        == "fn:src/system-settings.controller.ts#systemSettingsController.getSystemSettings"));
  }

  #[test]
  fn calls_method_on_local_new_instance() {
    let result = extract_repo(&[(
      "src/job.js",
      "class Service { create() {} }\nfunction run() { const service = new Service(); service.create(); }\n",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/job.js#run" && e.dst == "fn:src/job.js#Service.create"
    }));
  }

  #[test]
  fn calls_imported_const_via_require() {
    let result = extract_repo(&[
      (
        "src/run.js",
        "const {helper} = require('./util');\nfunction run() { helper(); }\n",
      ),
      (
        "src/util.js",
        "function helper() {}\nmodule.exports = {helper};\n",
      ),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/run.js#run" && e.dst == "fn:src/util.js#helper"
    }));
  }

  #[test]
  fn cjs_require_package_and_side_effect() {
    let result = extract_repo(&[(
      "src/a.js",
      "require('./models');\nconst mongoose = require('mongoose');\nfunction f() {}\n",
    )]);
    assert!(result.nodes.iter().any(|n| n.id == "pkg:mongoose"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "pkg:mongoose" }));
  }

  #[test]
  fn package_import_creates_pkg_node() {
    let result = extract_repo(&[("src/a.ts", "import pg from 'pg';\nexport function f() {}")]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "pkg:pg" && n.kind == "pkg"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "pkg:pg" }));
  }

  #[test]
  fn scoped_package_import() {
    let result = extract_repo(&[(
      "src/a.ts",
      "import { Module } from '@nestjs/common';\nexport function f() {}",
    )]);
    assert!(result.nodes.iter().any(|n| n.id == "pkg:@nestjs/common"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "pkg:@nestjs/common" }));
  }

  #[test]
  fn package_subpath_uses_package_name() {
    let result = extract_repo(&[(
      "src/a.ts",
      "import fp from 'lodash/fp';\nexport function f() {}",
    )]);
    assert!(result.nodes.iter().any(|n| n.id == "pkg:lodash"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "pkg:lodash" }));
  }

  fn tsconfig_paths() -> &'static str {
    r#"{
      "compilerOptions": {
        "baseUrl": ".",
        "paths": { "@/*": ["src/*"] }
      }
    }"#
  }

  #[test]
  fn alias_import_creates_edges() {
    let result = extract_repo(&[
      ("tsconfig.json", tsconfig_paths()),
      (
        "src/api/users.ts",
        "import { helper } from '@/api/util';\nexport function createUser() {}",
      ),
      ("src/api/util.ts", "export function helper() {}"),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS" && e.src == "mod:src/api/users" && e.dst == "mod:src/api/util"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPORTS" && e.src == "mod:src/api/users" && e.dst == "fn:src/api/util.ts#helper"
    }));
  }

  #[test]
  fn calls_via_alias_import() {
    let result = extract_repo(&[
      ("tsconfig.json", tsconfig_paths()),
      (
        "src/a.ts",
        "import { helper } from '@/b';\nfunction a() { helper(); }",
      ),
      ("src/b.ts", "export function helper() {}"),
    ]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:src/a.ts#a" && e.dst == "fn:src/b.ts#helper" }));
  }

  #[test]
  fn alias_import_jsonc_comments() {
    let result = extract_repo(&[
      (
        "tsconfig.json",
        r#"{
          // path aliases
          "compilerOptions": {
            "baseUrl": ".",
            "paths": { "@/*": ["src/*"], },
          },
        }"#,
      ),
      (
        "src/a.ts",
        "import { helper } from '@/b';\nexport function a() {}",
      ),
      ("src/b.ts", "export function helper() {}"),
    ]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "fn:src/b.ts#helper" }));
  }

  #[test]
  fn alias_without_tsconfig_creates_no_edge() {
    let result = extract_repo(&[
      (
        "src/a.ts",
        "import { helper } from '@/b';\nexport function a() {}",
      ),
      ("src/b.ts", "export function helper() {}"),
    ]);
    assert!(!result.edges.iter().any(|e| e.kind == "IMPORTS"));
  }

  #[test]
  fn package_import_with_tsconfig_still_creates_pkg() {
    let result = extract_repo(&[
      ("tsconfig.json", tsconfig_paths()),
      ("src/a.ts", "import pg from 'pg';\nexport function f() {}"),
    ]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "pkg:pg" }));
  }

  #[test]
  fn alias_import_via_relative_extends() {
    let result = extract_repo(&[
      ("tsconfig.json", r#"{ "extends": "./tsconfig.base.json" }"#),
      (
        "tsconfig.base.json",
        r#"{
          "compilerOptions": {
            "baseUrl": ".",
            "paths": { "@/*": ["src/*"] }
          }
        }"#,
      ),
      (
        "src/a.ts",
        "import { helper } from '@/b';\nexport function a() {}",
      ),
      ("src/b.ts", "export function helper() {}"),
    ]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "IMPORTS" && e.src == "mod:src/a" && e.dst == "fn:src/b.ts#helper" }));
  }

  #[test]
  fn calls_same_module() {
    let result = extract_repo(&[("src/a.ts", "function a() { b(); }\nfunction b() {}")]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:src/a.ts#a" && e.dst == "fn:src/a.ts#b" }));
  }

  #[test]
  fn calls_via_import() {
    let result = extract_repo(&[
      (
        "src/a.ts",
        "import { helper } from './b';\nfunction a() { helper(); }",
      ),
      ("src/b.ts", "export function helper() {}"),
    ]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:src/a.ts#a" && e.dst == "fn:src/b.ts#helper" }));
  }

  #[test]
  fn unique_method_call_resolves() {
    let result = extract_repo(&[(
      "src/User.ts",
      "export class User {\n  save() {}\n  persist() { this.save(); }\n}\nfunction a(u) { u.save(); }",
    )]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/User.ts#User.save"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/User.ts#a" && e.dst == "fn:src/User.ts#User.save"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:src/User.ts#User.persist"
        && e.dst == "fn:src/User.ts#User.save"
    }));
  }

  #[test]
  fn unique_optional_chain_method_call_resolves() {
    let result = extract_repo(&[(
      "src/User.ts",
      "export class User { save() {} }\nfunction a(u) { u?.save(); }",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/User.ts#a" && e.dst == "fn:src/User.ts#User.save"
    }));
  }

  #[test]
  fn unique_type_method_call_resolves() {
    let result = extract_repo(&[(
      "src/User.ts",
      "export class User { save() {} }\nfunction a() { User.save(); }",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/User.ts#a" && e.dst == "fn:src/User.ts#User.save"
    }));
  }

  #[test]
  fn ambiguous_method_name_creates_no_edge() {
    let result = extract_repo(&[(
      "src/a.ts",
      "class A { foo() {} }\nclass B { foo() {} }\nfunction a(x) { x.foo(); }",
    )]);
    assert!(!result.edges.iter().any(|e| e.kind == "CALLS"));
  }

  #[test]
  fn logger_error_does_not_call_unique_command_logger() {
    let result = extract_repo(&[(
      "src/a.ts",
      "export class CommandLogger { error() {} warn() {} }\nexport class Mutation {\n  sendEmail() { this.logger.error(); this.logger.warn(); }\n}\n",
    )]);
    assert!(!result.edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:src/a.ts#Mutation.sendEmail"
        && (e.dst == "fn:src/a.ts#CommandLogger.error" || e.dst == "fn:src/a.ts#CommandLogger.warn")
    }));
  }

  #[test]
  fn typed_command_logger_error_still_resolves() {
    let result = extract_repo(&[(
      "src/a.ts",
      "export class CommandLogger { error() {} }\nfunction a() { CommandLogger.error(); }\n",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == "fn:src/a.ts#a" && e.dst == "fn:src/a.ts#CommandLogger.error"
    }));
  }

  #[test]
  fn free_fn_calls_still_resolve_with_class_method() {
    let result = extract_repo(&[(
      "src/a.ts",
      "class User { save() {} }\nfunction helper() {}\nfunction a() { helper(); }",
    )]);
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "CALLS" && e.src == "fn:src/a.ts#a" && e.dst == "fn:src/a.ts#helper" }));
    assert!(!result
      .edges
      .iter()
      .any(|e| e.kind == "CALLS" && e.dst == "fn:src/a.ts#User.save"));
  }

  #[test]
  fn default_export() {
    let result = extract_repo(&[("src/App.ts", "export default () => {}")]);
    assert!(result.nodes.iter().any(|n| n.id == "fn:src/App.ts#default"));
  }

  #[test]
  fn class_and_method() {
    let result = extract_repo(&[("src/User.ts", "export class User { save() {} }")]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "class:src/User.ts#User"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/User.ts#User.save"));
  }

  #[test]
  fn class_extends_same_file() {
    let result = extract_repo(&[(
      "src/User.ts",
      "export class User {}\nexport class Admin extends User {}",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "EXTENDS" && e.src == "class:src/User.ts#Admin" && e.dst == "class:src/User.ts#User"
    }));
  }

  #[test]
  fn class_extends_same_file_js() {
    let result = extract_repo(&[(
      "src/User.js",
      "export class User {}\nexport class Admin extends User {}",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "EXTENDS" && e.src == "class:src/User.js#Admin" && e.dst == "class:src/User.js#User"
    }));
  }

  #[test]
  fn class_extends_cross_file() {
    let result = extract_repo(&[
      ("src/User.ts", "export class User {}"),
      ("src/Admin.ts", "export class Admin extends User {}"),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "EXTENDS"
        && e.src == "class:src/Admin.ts#Admin"
        && e.dst == "class:src/User.ts#User"
    }));
  }

  #[test]
  fn ambiguous_class_extends_creates_no_edge() {
    let result = extract_repo(&[
      ("src/a.ts", "export class User {}"),
      ("src/b.ts", "export class User {}"),
      ("src/Admin.ts", "export class Admin extends User {}"),
    ]);
    assert!(!result
      .edges
      .iter()
      .any(|e| e.kind == "EXTENDS" && e.src == "class:src/Admin.ts#Admin"));
  }

  #[test]
  fn class_implements_seed_class() {
    let result = extract_repo(&[(
      "src/User.ts",
      "export class User {}\nexport class Admin implements User {}",
    )]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "IMPLEMENTS"
        && e.src == "class:src/User.ts#Admin"
        && e.dst == "class:src/User.ts#User"
    }));
  }

  #[test]
  fn class_implements_unknown_interface_creates_no_edge() {
    let result = extract_repo(&[("src/a.ts", "export class Admin implements IFoo {}")]);
    assert!(!result.edges.iter().any(|e| e.kind == "IMPLEMENTS"));
  }

  #[test]
  fn class_extends_react_component_creates_no_edge() {
    let result = extract_repo(&[(
      "src/Card.ts",
      "export class Card extends React.Component {}",
    )]);
    assert!(!result.edges.iter().any(|e| e.kind == "EXTENDS"));
  }

  #[test]
  fn calls_from_inline_route_handler() {
    let result = extract_repo(&[
      (
        "src/routes/pipeline.ts",
        "import {JobService} from '../services/job';\n\
         export const router = Router();\n\
         router.post('/job/:id', mw, async (req, res) => {\n\
           const job = await new JobService().setOutput(req.body);\n\
           res.send(job);\n\
         });\n",
      ),
      (
        "src/services/job.ts",
        "export class JobService { setOutput(x) { return x; } }\n",
      ),
    ]);
    let caller = "fn:src/routes/pipeline.ts#POST /job/:id";
    assert!(result.nodes.iter().any(|n| n.id == caller));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS" && e.src == caller && e.dst == "fn:src/services/job.ts#JobService.setOutput"
    }));
  }

  #[test]
  fn calls_inherited_method_on_local_instance_and_this() {
    let result = extract_repo(&[
      (
        "src/base.js",
        "export class Base { create(x) { return this.save(x); } save(x) { return x; } }\n\
         export class Other { create(y) { return y; } }\n",
      ),
      (
        "src/child.js",
        "import {Base} from './base';\n\
         export class Child extends Base {}\n\
         export class Child2 extends Base { run() { return this.create(1); } }\n",
      ),
      (
        "src/route.js",
        "import {Child} from './child';\n\
         export function handler() { const service = new Child(); return service.create(1); }\n",
      ),
    ]);
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:src/route.js#handler"
        && e.dst == "fn:src/base.js#Base.create"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:src/child.js#Child2.run"
        && e.dst == "fn:src/base.js#Base.create"
    }));
  }

  #[test]
  fn calls_from_nested_graphql_resolver() {
    let result = extract_repo(&[
      (
        "src/schema/order.js",
        "const {GraphQLObjectType} = require('graphql');\n\
         const OrderService = require('../services/order');\n\
         module.exports = new GraphQLObjectType({\n\
           name: 'Mutation',\n\
           fields: () => ({\n\
             accept: {\n\
               type: SomeType,\n\
               async resolve(parent, args) {\n\
                 const service = new OrderService();\n\
                 return service.accept(args);\n\
               },\n\
             },\n\
           }),\n\
         });\n",
      ),
      (
        "src/services/order.js",
        "class OrderService {\n  accept(args) { return args; }\n}\nmodule.exports = OrderService;\n",
      ),
    ]);
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "fn:src/schema/order.js#accept.resolve"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CALLS"
        && e.src == "fn:src/schema/order.js#accept.resolve"
        && e.dst == "fn:src/services/order.js#OrderService.accept"
    }));
  }

  #[test]
  fn test_only_method_is_not_a_unique_call_target() {
    let result = extract_repo(&[
      (
        "src/controller.js",
        "function exportStatistic(Model) { return Model.find(); }\n",
      ),
      (
        "tests/fake.spec.js",
        "class FakeModel { find() {} }\nconst model = new FakeModel();\n",
      ),
    ]);
    assert!(!result
      .edges
      .iter()
      .any(|e| e.kind == "CALLS" && e.dst == "fn:tests/fake.spec.js#FakeModel.find"));
  }
}
