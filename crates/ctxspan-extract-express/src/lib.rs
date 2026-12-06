mod parse;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source, resolve_module_file, resolve_relative_module};

pub const CONFIDENCE: f32 = 0.90;
const MAX_MOUNT_DEPTH: usize = 8;

const HTTP_METHODS: &[(&str, &str)] = &[
  ("get", "GET"),
  ("post", "POST"),
  ("put", "PUT"),
  ("delete", "DELETE"),
  ("patch", "PATCH"),
  // `router.all('/x', handler)` — matches every method (dmp-backend uses it for
  // the enclave permission probe).
  ("all", "ALL"),
];

#[derive(Debug, Default, Clone, Copy)]
pub struct ExpressRoutesExtractor;

impl Extractor for ExpressRoutesExtractor {
  fn name(&self) -> &str {
    "express-routes"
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

    let seed_fns: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .cloned()
      .collect();
    let resolver = HandlerResolver::from_seed(&seed_fns);
    let indexed_files = ctx.files.clone();
    let ts_files: Vec<PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_ts_file(relative))
      .cloned()
      .collect();

    // Facts are per-file; mount chains are resolved sequentially below.
    let mut all_facts = ctx.map_files(&ts_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      let mut facts = FileFacts {
        file_path: file_path.clone(),
        ..FileFacts::default()
      };
      collect_facts(
        tree.root_node(),
        &source,
        &file_path,
        &indexed_files,
        &mut facts,
      );
      Ok(facts)
    })?;

    let mut facts_by_file = facts_map(&all_facts);

    // `app.use(routesRouter)` without a path prefix is a mount too. Promoting
    // these first keeps the mount tree (and therefore the middleware scope)
    // complete.
    let mut bare_mounts: Vec<(usize, (String, String, String))> = Vec::new();
    for (idx, facts) in all_facts.iter().enumerate() {
      for (receiver, argument, _) in &facts.use_calls {
        if resolve_router(&facts_by_file, &facts.file_path, argument).is_some() {
          bare_mounts.push((idx, (receiver.clone(), String::new(), argument.clone())));
        }
      }
    }
    for (idx, mount) in bare_mounts {
      all_facts[idx].mounts.push(mount);
    }
    facts_by_file = facts_map(&all_facts);

    let incoming = mount_incoming(&all_facts, &facts_by_file);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut route_records: Vec<(String, Option<RouterKey>, String)> = Vec::new();
    for facts in &all_facts {
      for route in &facts.routes {
        // A route is a contract even when its handler cannot be resolved
        // (a factory, an unknown controller method). Emit the node without
        // `HANDLES` and let coverage report `no_handler` instead of hiding the
        // endpoint from the graph.
        let fn_id = match &route.handler {
          RouteHandler::Named(name) => resolver.resolve_handler(facts, name),
          RouteHandler::Inline { line } => Some(inline_handler_id(
            &mut nodes,
            &facts.file_path,
            &route.method,
            &route.path,
            *line,
          )),
        };
        let paths = mounted_route_paths(
          &route.object,
          &facts.file_path,
          &route.path,
          &facts_by_file,
          &incoming,
        );
        for path in paths {
          let route_id = push_route(
            &mut nodes,
            &mut edges,
            &route.method,
            &path,
            fn_id.as_deref(),
            &facts.file_path,
            route.line,
          );
          route_records.push((
            route_id,
            resolve_router(&facts_by_file, &facts.file_path, &route.object),
            facts.file_path.clone(),
          ));
        }
      }
    }

    apply_middleware_edges(
      &all_facts,
      &facts_by_file,
      &resolver,
      &route_records,
      &mut edges,
    );

    Ok(ExtractResult { nodes, edges })
  }
}

struct HandlerResolver {
  by_path_name: HashMap<(String, String), String>,
  by_name: HashMap<String, Vec<String>>,
}

impl HandlerResolver {
  fn from_seed(seed_fns: &[Node]) -> Self {
    let mut by_path_name = HashMap::new();
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for node in seed_fns {
      let Some(name) = fn_name(node) else {
        continue;
      };
      if let Some(path) = node.path.clone() {
        by_path_name.insert((path, name.clone()), node.id.clone());
      }
      by_name.entry(name).or_default().push(node.id.clone());
    }
    Self {
      by_path_name,
      by_name,
    }
  }

  fn resolve_handler(&self, facts: &FileFacts, handler: &str) -> Option<String> {
    if let Some((object, method)) = handler.split_once('.') {
      if let Some(target) = facts.default_imports.get(object) {
        if let Some(id) = self.by_path_name.get(&(target.clone(), method.to_owned())) {
          return Some(id.clone());
        }
      }
      // `const {controller} = require('./x')` — the object itself is named.
      if let Some((target, exported)) = facts.named_imports.get(object) {
        if let Some(id) = self
          .by_path_name
          .get(&(target.clone(), format!("{exported}.{method}")))
        {
          return Some(id.clone());
        }
      }
    } else if let Some((target, exported)) = facts.named_imports.get(handler) {
      // `import {downloadLog} from './download-log'`: resolve through the import,
      // not by a global name that another module may also define.
      if let Some(id) = self.by_path_name.get(&(target.clone(), exported.clone())) {
        return Some(id.clone());
      }
    }
    self.resolve(&facts.file_path, handler)
  }

  fn resolve(&self, file_path: &str, handler: &str) -> Option<String> {
    if let Some(id) = self
      .by_path_name
      .get(&(file_path.to_owned(), handler.to_owned()))
    {
      return Some(id.clone());
    }
    let matches = self.by_name.get(handler)?;
    if matches.len() == 1 {
      Some(matches[0].clone())
    } else {
      None
    }
  }
}

fn fn_name(node: &Node) -> Option<String> {
  if let Some(name) = node.name.clone() {
    return Some(name);
  }
  let id = node.id.strip_prefix("fn:")?;
  id.rsplit_once('#').map(|(_, name)| name.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RouterKey {
  file: String,
  ident: String,
}

#[derive(Debug, Clone, Default)]
struct FileFacts {
  file_path: String,
  router_idents: HashSet<String>,
  /// `const app = express()` — app-level `app.use(fn)` applies to every route
  /// mounted under it, not just to the routes declared in this file.
  app_idents: HashSet<String>,
  default_export: Option<String>,
  default_imports: HashMap<String, String>,
  /// Local name -> (target file, named export). `const {router: r} = require('./x')`.
  named_imports: HashMap<String, (String, String)>,
  routes: Vec<PendingRoute>,
  mounts: Vec<(String, String, String)>,
  /// `app.use(fn)` / `router.use(fn)` where `fn` is passed by reference.
  /// `(receiver, middleware identifier, line)`.
  use_calls: Vec<(String, String, u32)>,
}

#[derive(Debug, Clone)]
struct PendingRoute {
  object: String,
  method: String,
  path: String,
  handler: RouteHandler,
  line: u32,
}

/// Named handler resolved through the seed, or an inline `(req, res) => {}`.
/// Inline handlers get a synthetic `fn` node keyed by the route itself so
/// `HANDLES` never points at a middleware (`router.post(path, mw, async …)`).
#[derive(Debug, Clone)]
enum RouteHandler {
  Named(String),
  Inline { line: u32 },
}

fn collect_facts(
  node: TsNode,
  source: &str,
  file_path: &str,
  indexed_files: &[PathBuf],
  facts: &mut FileFacts,
) {
  if let Some(ident) = parse_router_binding(node, source) {
    facts.router_idents.insert(ident);
  }
  if let Some(ident) = parse_app_binding(node, source) {
    facts.app_idents.insert(ident);
  }
  if let Some(ident) = parse_export_default_ident(node, source) {
    facts.default_export = Some(ident);
  }
  if let Some((ident, specifier)) = parse_default_import(node, source) {
    if let Some(module_path) = resolve_relative_module(file_path, &specifier) {
      if let Some(target) = resolve_module_file(&module_path, indexed_files) {
        facts.default_imports.insert(ident, target);
      }
    }
  }
  if let Some((ident, specifier)) = parse_require_binding(node, source) {
    if let Some(module_path) = resolve_relative_module(file_path, &specifier) {
      if let Some(target) = resolve_module_file(&module_path, indexed_files) {
        facts.default_imports.insert(ident, target);
      }
    }
  }
  for (local, specifier, exported) in parse_named_imports(node, source) {
    if let Some(module_path) = resolve_relative_module(file_path, &specifier) {
      if let Some(target) = resolve_module_file(&module_path, indexed_files) {
        facts.named_imports.insert(local, (target, exported));
      }
    }
  }
  if let Some(route) = parse_route_call(node, source) {
    facts.routes.push(route);
  }
  if let Some((receiver, path, child)) = parse_mount_call(node, source) {
    match child {
      MountChild::Ident(ident) => facts.mounts.push((receiver, path, ident)),
      // `router.use('/auth', require('./auth'))` — resolve the inline require
      // to a module and mount through a synthetic local name.
      MountChild::Require(specifier) => {
        if let Some(module_path) = resolve_relative_module(file_path, &specifier) {
          if let Some(target) = resolve_module_file(&module_path, indexed_files) {
            let ident = format!("__require:{target}");
            facts.default_imports.insert(ident.clone(), target);
            facts.mounts.push((receiver, path, ident));
          }
        }
      }
    }
  }
  if let Some((receiver, arguments)) = parse_use_argument(node, source) {
    let line = line_number(node.start_position().row);
    for argument in arguments {
      facts.use_calls.push((receiver.clone(), argument, line));
    }
  }

  for i in 0..node.named_child_count() {
    collect_facts(
      node.named_child(i).unwrap(),
      source,
      file_path,
      indexed_files,
      facts,
    );
  }
}

fn resolve_router(
  facts_by_file: &HashMap<String, FileFacts>,
  file_path: &str,
  ident: &str,
) -> Option<RouterKey> {
  let facts = facts_by_file.get(file_path)?;
  if facts.router_idents.contains(ident) {
    return Some(RouterKey {
      file: file_path.to_owned(),
      ident: ident.to_owned(),
    });
  }
  if let Some((target, exported)) = facts.named_imports.get(ident) {
    let target_facts = facts_by_file.get(target)?;
    if !target_facts.router_idents.contains(exported) {
      return None;
    }
    return Some(RouterKey {
      file: target.clone(),
      ident: exported.clone(),
    });
  }
  let target = facts.default_imports.get(ident)?;
  let target_facts = facts_by_file.get(target)?;
  let exported = target_facts.default_export.as_ref()?;
  if !target_facts.router_idents.contains(exported) {
    return None;
  }
  Some(RouterKey {
    file: target.clone(),
    ident: exported.clone(),
  })
}

fn mount_incoming(
  all_facts: &[FileFacts],
  facts_by_file: &HashMap<String, FileFacts>,
) -> HashMap<RouterKey, Vec<(Option<RouterKey>, String)>> {
  let mut incoming: HashMap<RouterKey, Vec<(Option<RouterKey>, String)>> = HashMap::new();
  for facts in all_facts {
    for (parent_ident, prefix, child_ident) in &facts.mounts {
      let Some(child) = resolve_router(facts_by_file, &facts.file_path, child_ident) else {
        continue;
      };
      let parent = resolve_router(facts_by_file, &facts.file_path, parent_ident);
      incoming
        .entry(child)
        .or_default()
        .push((parent, prefix.clone()));
    }
  }
  incoming
}

fn prefixes_for(
  key: &RouterKey,
  incoming: &HashMap<RouterKey, Vec<(Option<RouterKey>, String)>>,
  visiting: &mut HashSet<RouterKey>,
  depth: usize,
) -> Vec<String> {
  if depth > MAX_MOUNT_DEPTH {
    return vec![String::new()];
  }
  let Some(parents) = incoming.get(key) else {
    return vec![String::new()];
  };
  if parents.is_empty() {
    return vec![String::new()];
  }
  if !visiting.insert(key.clone()) {
    return vec![String::new()];
  }
  let mut out = Vec::new();
  for (parent, prefix) in parents {
    match parent {
      None => out.push(join_http_path(&[prefix])),
      Some(p) => {
        for pre in prefixes_for(p, incoming, visiting, depth + 1) {
          out.push(join_http_path(&[&pre, prefix]));
        }
      }
    }
  }
  visiting.remove(key);
  if out.is_empty() {
    vec![String::new()]
  } else {
    out
  }
}

fn join_http_path(parts: &[&str]) -> String {
  let mut segs = Vec::new();
  for part in parts {
    for seg in part.split('/') {
      if !seg.is_empty() {
        segs.push(seg);
      }
    }
  }
  if segs.is_empty() {
    "/".to_owned()
  } else {
    format!("/{}", segs.join("/"))
  }
}

fn mounted_route_paths(
  object_ident: &str,
  file_path: &str,
  route_path: &str,
  facts_by_file: &HashMap<String, FileFacts>,
  incoming: &HashMap<RouterKey, Vec<(Option<RouterKey>, String)>>,
) -> Vec<String> {
  let Some(key) = resolve_router(facts_by_file, file_path, object_ident) else {
    return vec![route_path.to_owned()];
  };
  prefixes_for(&key, incoming, &mut HashSet::new(), 0)
    .into_iter()
    .map(|pre| join_http_path(&[&pre, route_path]))
    .collect()
}

fn parse_router_binding(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "variable_declarator" {
    return None;
  }
  let name = node.child_by_field_name("name")?;
  if name.kind() != "identifier" {
    return None;
  }
  let value = node.child_by_field_name("value")?;
  if !is_router_factory(value, source) {
    return None;
  }
  Some(node_text(name, source))
}

fn is_router_factory(node: TsNode, source: &str) -> bool {
  if node.kind() != "call_expression" && node.kind() != "new_expression" {
    return false;
  }
  let Some(function) = node.child_by_field_name("function").or_else(|| {
    // `new express.Router()` names the constructor in the `constructor` field.
    node.child_by_field_name("constructor")
  }) else {
    return false;
  };
  match function.kind() {
    "identifier" => node_text(function, source) == "Router",
    "member_expression" => function
      .child_by_field_name("property")
      .is_some_and(|p| node_text(p, source) == "Router"),
    _ => false,
  }
}

/// `const app = express()` — the root application object. It is not a
/// `Router`, but `app.use(fn)` still applies to the whole mounted tree.
fn parse_app_binding(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "variable_declarator" {
    return None;
  }
  let name = node.child_by_field_name("name")?;
  if name.kind() != "identifier" {
    return None;
  }
  let value = node.child_by_field_name("value")?;
  if value.kind() != "call_expression" {
    return None;
  }
  let function = value.child_by_field_name("function")?;
  let is_express = match function.kind() {
    "identifier" => node_text(function, source) == "express",
    "member_expression" => function
      .child_by_field_name("property")
      .is_some_and(|p| node_text(p, source) == "express"),
    _ => false,
  };
  is_express.then(|| node_text(name, source))
}

/// `app.use(fn)`, `router.use(fn)` and `app.use(fn())` — middleware passed by
/// reference. Path-prefixed mounts and routers are handled elsewhere.
fn parse_use_argument(node: TsNode, source: &str) -> Option<(String, Vec<String>)> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  if node_text(property, source) != "use" {
    return None;
  }
  let object = function.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  if args.named_child_count() != 1 {
    return None;
  }
  let arg = args.named_child(0)?;
  let idents = match arg.kind() {
    "identifier" => vec![node_text(arg, source)],
    // `app.use(jwtMiddleware())`: the factory result is the middleware.
    "call_expression" => {
      let callee = arg.child_by_field_name("function")?;
      if callee.kind() != "identifier" {
        return None;
      }
      vec![node_text(callee, source)]
    }
    // `app.use(async (req, res, next) => { userMiddleware(req, res, next); })`
    // — the middleware is called inside the inline registration wrapper.
    "arrow_function" | "function" | "function_expression" => {
      let mut idents = Vec::new();
      collect_called_identifiers(arg, source, &mut idents);
      idents
    }
    _ => return None,
  };
  if idents.is_empty() {
    return None;
  }
  Some((node_text(object, source), idents))
}

fn collect_called_identifiers(node: TsNode, source: &str, out: &mut Vec<String>) {
  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if function.kind() == "identifier" {
        let name = node_text(function, source);
        if !name.is_empty() {
          out.push(name);
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_called_identifiers(node.named_child(i).unwrap(), source, out);
  }
}

fn parse_export_default_ident(node: TsNode, source: &str) -> Option<String> {
  // `module.exports = router` is the CommonJS default export. Without it a
  // mounted router is invisible and `app.use(fn)` cannot find its routes.
  if node.kind() == "assignment_expression" {
    let left = node.child_by_field_name("left")?;
    let right = node.child_by_field_name("right")?;
    if right.kind() != "identifier" {
      return None;
    }
    let object = left.child_by_field_name("object")?;
    let property = left.child_by_field_name("property")?;
    if object.kind() == "identifier"
      && node_text(object, source) == "module"
      && node_text(property, source) == "exports"
    {
      return Some(node_text(right, source));
    }
    return None;
  }
  if node.kind() != "export_statement" {
    return None;
  }
  let mut saw_default = false;
  let mut ident = None;
  let mut cursor = node.walk();
  for child in node.children(&mut cursor) {
    let kind = child.kind();
    let text = node_text(child, source);
    if kind == "default" || text == "default" {
      saw_default = true;
    } else if kind == "identifier" {
      ident = Some(text);
    }
  }
  if saw_default {
    ident
  } else {
    None
  }
}

fn parse_default_import(node: TsNode, source: &str) -> Option<(String, String)> {
  if node.kind() != "import_statement" {
    return None;
  }
  let source_node = node.child_by_field_name("source")?;
  let specifier = string_literal_text(source_node, source)?;
  let clause = node.named_child(0)?;
  let ident_node = match clause.kind() {
    "identifier" => clause,
    "import_clause" => {
      let inner = clause.named_child(0)?;
      match inner.kind() {
        "identifier" => inner,
        // `import * as downloadController from './download.controller'`
        "namespace_import" => inner.named_child(inner.named_child_count().saturating_sub(1))?,
        _ => return None,
      }
    }
    _ => return None,
  };
  Some((node_text(ident_node, source), specifier))
}

fn parse_require_binding(node: TsNode, source: &str) -> Option<(String, String)> {
  if node.kind() != "variable_declarator" {
    return None;
  }
  let name = node.child_by_field_name("name")?;
  if name.kind() != "identifier" {
    return None;
  }
  let value = node.child_by_field_name("value")?;
  if value.kind() != "call_expression" {
    return None;
  }
  let function = value.child_by_field_name("function")?;
  // `const mw = require('./mw')();` — a factory call. The module's default
  // export is the function that matters, so resolve through the inner require.
  let require_call = if function.kind() == "call_expression" {
    function
  } else {
    value
  };
  let require_fn = require_call.child_by_field_name("function")?;
  if require_fn.kind() != "identifier" || node_text(require_fn, source) != "require" {
    return None;
  }
  let first = require_call
    .child_by_field_name("arguments")?
    .named_child(0)?;
  let specifier = string_literal_text(first, source)?;
  Some((node_text(name, source), specifier))
}

/// `const {router: x} = require('./mod')` and
/// `import {router as x} from './mod'`: local -> (specifier, named export).
fn parse_named_imports(node: TsNode, source: &str) -> Vec<(String, String, String)> {
  let mut out = Vec::new();
  if node.kind() == "import_statement" {
    let Some(specifier) = node
      .child_by_field_name("source")
      .and_then(|n| string_literal_text(n, source))
    else {
      return out;
    };
    collect_import_specifiers(node, source, &specifier, &mut out);
    return out;
  }
  if node.kind() != "variable_declarator" {
    return out;
  }
  let Some(name) = node.child_by_field_name("name") else {
    return out;
  };
  if name.kind() != "object_pattern" {
    return out;
  }
  let Some(value) = node.child_by_field_name("value") else {
    return out;
  };
  if value.kind() != "call_expression" {
    return out;
  }
  let Some(function) = value.child_by_field_name("function") else {
    return out;
  };
  if function.kind() != "identifier" || node_text(function, source) != "require" {
    return out;
  }
  let Some(specifier) = value
    .child_by_field_name("arguments")
    .and_then(|args| args.named_child(0))
    .and_then(|n| string_literal_text(n, source))
  else {
    return out;
  };
  for i in 0..name.named_child_count() {
    let child = name.named_child(i).unwrap();
    match child.kind() {
      "pair" | "pair_pattern" => {
        let (Some(key), Some(value)) = (
          child.child_by_field_name("key"),
          child.child_by_field_name("value"),
        ) else {
          continue;
        };
        if matches!(key.kind(), "identifier" | "property_identifier")
          && value.kind() == "identifier"
        {
          out.push((
            node_text(value, source),
            specifier.clone(),
            node_text(key, source),
          ));
        }
      }
      "shorthand_property_identifier_pattern" => {
        let imported = node_text(child, source);
        if !imported.is_empty() {
          out.push((imported.clone(), specifier.clone(), imported));
        }
      }
      _ => {}
    }
  }
  out
}

fn collect_import_specifiers(
  node: TsNode,
  source: &str,
  specifier: &str,
  out: &mut Vec<(String, String, String)>,
) {
  if node.kind() == "import_specifier" {
    let Some(name) = node.child_by_field_name("name") else {
      return;
    };
    let imported = node_text(name, source);
    if imported.is_empty() {
      return;
    }
    let local = node
      .child_by_field_name("alias")
      .map(|n| node_text(n, source))
      .filter(|s| !s.is_empty())
      .unwrap_or_else(|| imported.clone());
    out.push((local, specifier.to_owned(), imported));
    return;
  }
  for i in 0..node.named_child_count() {
    collect_import_specifiers(node.named_child(i).unwrap(), source, specifier, out);
  }
}

fn parse_mount_call(node: TsNode, source: &str) -> Option<(String, String, MountChild)> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  if node_text(property, source) != "use" {
    return None;
  }
  let object = function.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let path = route_path_literal(args.named_child(0)?, source)?;
  let child = args.named_child(1)?;
  let mount_child = match child.kind() {
    "identifier" => MountChild::Ident(node_text(child, source)),
    "call_expression" => {
      let callee = child.child_by_field_name("function")?;
      if callee.kind() != "identifier" || node_text(callee, source) != "require" {
        return None;
      }
      let first = child.child_by_field_name("arguments")?.named_child(0)?;
      MountChild::Require(string_literal_text(first, source)?)
    }
    _ => return None,
  };
  Some((node_text(object, source), path, mount_child))
}

#[derive(Debug, Clone)]
enum MountChild {
  Ident(String),
  Require(String),
}

fn parse_route_call(node: TsNode, source: &str) -> Option<PendingRoute> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  let method = http_method(&node_text(property, source))?;
  let object_ident = call_object_ident(function, source)?;
  let args_node = node.child_by_field_name("arguments")?;
  let first = args_node.named_child(0)?;

  let (path, handler, line) = if let Some(path) = route_path_literal(first, source) {
    let handler = route_handler_after(args_node, 1, source)?;
    (path, handler, line_number(first.start_position().row))
  } else {
    let object = function.child_by_field_name("object")?;
    let (path, line) = route_path_from_chain(object, source)?;
    let handler = route_handler_after(args_node, 0, source)?;
    (path, handler, line)
  };

  Some(PendingRoute {
    object: object_ident,
    method,
    path,
    handler,
    line,
  })
}

fn call_object_ident(function: TsNode, source: &str) -> Option<String> {
  let mut node = function.child_by_field_name("object")?;
  loop {
    match node.kind() {
      "identifier" => return Some(node_text(node, source)),
      "member_expression" => {
        node = node.child_by_field_name("object")?;
      }
      "call_expression" => {
        let inner = node.child_by_field_name("function")?;
        if inner.kind() == "member_expression" {
          node = inner.child_by_field_name("object")?;
          continue;
        }
        return None;
      }
      _ => return None,
    }
  }
}

fn route_path_from_chain(mut node: TsNode, source: &str) -> Option<(String, u32)> {
  loop {
    match node.kind() {
      "call_expression" => {
        let function = node.child_by_field_name("function")?;
        if function.kind() == "member_expression" {
          let property = function.child_by_field_name("property")?;
          if node_text(property, source) == "route" {
            let first = node.child_by_field_name("arguments")?.named_child(0)?;
            let path = route_path_literal(first, source)?;
            return Some((path, line_number(first.start_position().row)));
          }
          node = function.child_by_field_name("object")?;
          continue;
        }
        return None;
      }
      "member_expression" => {
        node = node.child_by_field_name("object")?;
      }
      _ => return None,
    }
  }
}

fn http_method(name: &str) -> Option<String> {
  HTTP_METHODS
    .iter()
    .find(|(ident, _)| *ident == name)
    .map(|(_, method)| (*method).to_owned())
}

fn route_handler_after(args: TsNode, start: usize, source: &str) -> Option<RouteHandler> {
  let count = args.named_child_count();
  if start >= count {
    return None;
  }
  for i in (start..count).rev() {
    let Some(node) = args.named_child(i) else {
      continue;
    };
    if is_function_expression(node) {
      return Some(RouteHandler::Inline {
        line: line_number(node.start_position().row),
      });
    }
    if let Some(name) = handler_name(node, source) {
      return Some(RouteHandler::Named(name));
    }
  }
  None
}

fn is_function_expression(node: TsNode) -> bool {
  matches!(
    node.kind(),
    "arrow_function" | "function" | "function_expression"
  )
}

/// A stable node for an inline `(req, res) => {}` route handler. Without it the
/// extractor used to fall back to the first named middleware, so
/// `router.post(path, mw, async …)` attributed `HANDLES` to `mw`.
fn inline_handler_id(
  nodes: &mut Vec<Node>,
  file_path: &str,
  method: &str,
  path: &str,
  line: u32,
) -> String {
  let name = format!("{method} {path}");
  let id = format!("fn:{file_path}#{name}");
  if !nodes.iter().any(|n| n.id == id) {
    nodes.push(Node {
      id: id.clone(),
      kind: "fn".to_owned(),
      name: Some(name),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  id
}

fn handler_name(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "identifier" => Some(node_text(node, source)),
    "member_expression" => class_method_name(node, source),
    "call_expression" => {
      let args = node.child_by_field_name("arguments")?;
      if args.named_child_count() != 1 {
        return None;
      }
      let inner = args.named_child(0)?;
      class_method_name(inner, source)
    }
    _ => None,
  }
}

fn class_method_name(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "member_expression" {
    return None;
  }
  let object = node.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let property = node.child_by_field_name("property")?;
  Some(format!(
    "{}.{}",
    node_text(object, source),
    node_text(property, source)
  ))
}

fn route_path_literal(node: TsNode, source: &str) -> Option<String> {
  let path = string_literal_text(node, source)?;
  if path.starts_with('/') {
    Some(path)
  } else {
    None
  }
}

fn push_route(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  method: &str,
  path: &str,
  fn_id: Option<&str>,
  file_path: &str,
  line: u32,
) -> String {
  let qualifier = format!("{method} {path}");
  let route_id = format!("route:{qualifier}");
  if !nodes.iter().any(|n| n.id == route_id) {
    nodes.push(Node {
      id: route_id.clone(),
      kind: "route".to_owned(),
      name: Some(qualifier),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  let Some(fn_id) = fn_id else {
    return route_id;
  };
  if edges
    .iter()
    .any(|e| e.src == route_id && e.dst == fn_id && e.kind == "HANDLES")
  {
    return route_id;
  }
  edges.push(Edge::new(route_id.clone(), fn_id, "HANDLES", CONFIDENCE).observed(file_path, line));
  route_id
}

fn facts_map(all_facts: &[FileFacts]) -> HashMap<String, FileFacts> {
  all_facts
    .iter()
    .map(|f| (f.file_path.clone(), f.clone()))
    .collect()
}

/// Resolve `app.use(fn)` / `router.use(fn)` to the function it registers and
/// connect every route that the registration covers.
///
/// The edge is a low-confidence `CALLS` from `route:` to the middleware. It is
/// what makes `impact src/userMiddleware.js` reach the routes instead of
/// reporting "0 affected"; without it a middleware change looks harmless.
fn apply_middleware_edges(
  all_facts: &[FileFacts],
  facts_by_file: &HashMap<String, FileFacts>,
  resolver: &HandlerResolver,
  route_records: &[(String, Option<RouterKey>, String)],
  edges: &mut Vec<Edge>,
) {
  for facts in all_facts {
    for (receiver, ident, line) in &facts.use_calls {
      // Bare router mounts are not middleware.
      if resolve_router(facts_by_file, &facts.file_path, ident).is_some() {
        continue;
      }
      let Some(middleware) = resolve_middleware_fn(facts, facts_by_file, ident, resolver) else {
        continue;
      };
      let scoped = if let Some(key) = resolve_router(facts_by_file, &facts.file_path, receiver) {
        Some(routers_under(&key, all_facts, facts_by_file))
      } else if facts.app_idents.contains(receiver) {
        Some(app_routers(
          &facts.file_path,
          receiver,
          all_facts,
          facts_by_file,
        ))
      } else {
        None
      };
      let Some(scoped) = scoped else {
        continue;
      };
      for (route_id, route_key, route_file) in route_records {
        let covered = match route_key {
          Some(key) => scoped.contains(key),
          // `app.get(...)` in the same file is inside the app scope. Routes in
          // other files without a router key are not assumed to belong to it.
          None => facts.app_idents.contains(receiver) && route_file == &facts.file_path,
        };
        if !covered {
          continue;
        }
        if edges
          .iter()
          .any(|e| e.src == *route_id && e.dst == middleware && e.kind == "CALLS")
        {
          continue;
        }
        edges.push(
          Edge::new(route_id.clone(), middleware.clone(), "CALLS", 0.60)
            .observed(&facts.file_path, *line),
        );
      }
    }
  }
}

fn resolve_middleware_fn(
  facts: &FileFacts,
  facts_by_file: &HashMap<String, FileFacts>,
  ident: &str,
  resolver: &HandlerResolver,
) -> Option<String> {
  if let Some((target, exported)) = facts.named_imports.get(ident) {
    if let Some(id) = resolver
      .by_path_name
      .get(&(target.clone(), exported.clone()))
    {
      return Some(id.clone());
    }
    let actual = if exported == "default" {
      facts_by_file
        .get(target)
        .and_then(|f| f.default_export.clone())
        .unwrap_or_else(|| "default".to_owned())
    } else {
      exported.clone()
    };
    return resolver
      .by_path_name
      .get(&(target.clone(), actual))
      .cloned();
  }
  if let Some(target) = facts.default_imports.get(ident) {
    let actual = facts_by_file
      .get(target)
      .and_then(|f| f.default_export.clone())
      .unwrap_or_else(|| "default".to_owned());
    return resolver
      .by_path_name
      .get(&(target.clone(), actual))
      .cloned()
      .or_else(|| {
        resolver
          .by_path_name
          .get(&(target.clone(), "default".to_owned()))
          .cloned()
      });
  }
  resolver.resolve(&facts.file_path, ident)
}

fn routers_under(
  root: &RouterKey,
  all_facts: &[FileFacts],
  facts_by_file: &HashMap<String, FileFacts>,
) -> HashSet<RouterKey> {
  let mut scope = HashSet::new();
  scope.insert(root.clone());
  loop {
    let mut added = false;
    for facts in all_facts {
      for (parent, _, child) in &facts.mounts {
        let Some(parent_key) = resolve_router(facts_by_file, &facts.file_path, parent) else {
          continue;
        };
        let Some(child_key) = resolve_router(facts_by_file, &facts.file_path, child) else {
          continue;
        };
        if scope.contains(&parent_key) && scope.insert(child_key) {
          added = true;
        }
      }
    }
    if !added {
      break;
    }
  }
  scope
}

/// Routers mounted from `app` in the file that declares it. `app` itself is
/// not a `RouterKey`, so the roots are its direct children.
fn app_routers(
  file_path: &str,
  app_ident: &str,
  all_facts: &[FileFacts],
  facts_by_file: &HashMap<String, FileFacts>,
) -> HashSet<RouterKey> {
  let mut scope = HashSet::new();
  for facts in all_facts {
    if facts.file_path != file_path {
      continue;
    }
    for (parent, _, child) in &facts.mounts {
      if parent != app_ident {
        continue;
      }
      if let Some(key) = resolve_router(facts_by_file, &facts.file_path, child) {
        scope.extend(routers_under(&key, all_facts, facts_by_file));
      }
    }
  }
  scope
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "string" {
    return None;
  }
  Some(unquote(&node_text(node, source)))
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 {
    let bytes = s.as_bytes();
    if (bytes[0] == b'"' && bytes[s.len() - 1] == b'"')
      || (bytes[0] == b'\'' && bytes[s.len() - 1] == b'\'')
    {
      return s[1..s.len() - 1].to_owned();
    }
  }
  s.to_owned()
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-express-extract-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    for (rel, content) in files {
      let path = tmp.join(rel);
      if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
      }
      std::fs::write(path, content).unwrap();
    }

    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed.to_vec(),
      Vec::new(),
    );
    let result = ExpressRoutesExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn seed_fn(id: &str, name: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: "fn".to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
      line: None,
    }
  }

  fn handles(result: &ExtractResult, route: &str, fn_id: &str) -> bool {
    result
      .edges
      .iter()
      .any(|e| e.kind == "HANDLES" && e.src == route && e.dst == fn_id && e.confidence >= 0.85)
  }

  #[test]
  fn app_get_and_post() {
    let seed = vec![
      seed_fn("fn:src/routes.ts#getUsers", "getUsers", "src/routes.ts"),
      seed_fn("fn:src/routes.ts#createUser", "createUser", "src/routes.ts"),
    ];
    let source = r#"
export function getUsers() {}
export function createUser() {}
export function mount(app) {
  app.get('/users', getUsers);
  app.post('/users', createUser);
}
"#;
    let result = extract_with_seed(&[("src/routes.ts", source)], &seed);
    let route = result
      .nodes
      .iter()
      .find(|n| n.id == "route:GET /users")
      .expect("route");
    assert_eq!(route.line, Some(5));
    let handles_users = result
      .edges
      .iter()
      .find(|e| e.kind == "HANDLES" && e.src == "route:GET /users")
      .expect("HANDLES");
    assert_eq!(handles_users.source_line, Some(5));
    assert_eq!(handles_users.source_path.as_deref(), Some("src/routes.ts"));
    assert!(handles(
      &result,
      "route:GET /users",
      "fn:src/routes.ts#getUsers"
    ));
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/routes.ts#createUser"
    ));
  }

  #[test]
  fn router_with_param_and_middleware() {
    let seed = vec![seed_fn(
      "fn:src/users.ts#getUser",
      "getUser",
      "src/users.ts",
    )];
    let source = r#"
export function getUser() {}
export function routes(router) {
  router.get('/users/:id', auth, getUser);
}
"#;
    let result = extract_with_seed(&[("src/users.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /users/:id",
      "fn:src/users.ts#getUser"
    ));
  }

  #[test]
  fn chained_route_get() {
    let seed = vec![seed_fn(
      "fn:src/app.ts#listUsers",
      "listUsers",
      "src/app.ts",
    )];
    let source = r#"
export function listUsers() {}
export function mount(router) {
  router.route('/users').get(listUsers);
}
"#;
    let result = extract_with_seed(&[("src/app.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /users",
      "fn:src/app.ts#listUsers"
    ));
  }

  #[test]
  fn unique_name_from_other_file() {
    let seed = vec![seed_fn(
      "fn:src/handlers.ts#createUser",
      "createUser",
      "src/handlers.ts",
    )];
    let result = extract_with_seed(
      &[(
        "src/app.ts",
        "export function mount(app) { app.post('/api/users', createUser); }",
      )],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /api/users",
      "fn:src/handlers.ts#createUser"
    ));
  }

  #[test]
  fn destructured_router_require_mounts_ts_named_export() {
    let seed = vec![seed_fn(
      "fn:src/routes/download.controller.ts#download",
      "download",
      "src/routes/download.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/routes/download.controller.ts",
          "export function download(req, res) { res.end(); }\n",
        ),
        (
          "src/routes/child.ts",
          "import {Router} from 'express';\nimport * as controller from './download.controller';\nexport const router = Router();\nrouter.get('/download', controller.download);\n",
        ),
        (
          "src/routes/index.js",
          "const {Router} = require('express');\nconst {router: child} = require('./child');\nconst router = Router();\nrouter.use('/glossary-terms', child);\nmodule.exports = router;\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:GET /glossary-terms/download",
      "fn:src/routes/download.controller.ts#download"
    ));
  }

  #[test]
  fn wrapper_class_method_from_other_file() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let source = r#"
export function routes(router) {
  router.get('/roles', (req, res, next) => { next(); }, wrapper(UserController.getRoles));
}
"#;
    let result = extract_with_seed(&[("src/routes/user.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /roles",
      "fn:src/controllers/user.ts#UserController.getRoles"
    ));
  }

  #[test]
  fn wrapper_multiline_no_semicolon() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let source = r#"
const router = express.Router()
router.get(
  '/roles',
  (req, res, next) => {
    CheckAuth.check(req, res, next, 'user_create')
  },
  wrapper(UserController.getRoles)
)
"#;
    let result = extract_with_seed(&[("src/routes/user/index.ts", source)], &seed);
    assert!(
      handles(
        &result,
        "route:GET /roles",
        "fn:src/controllers/user.ts#UserController.getRoles"
      ),
      "nodes={:?} edges={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn member_expression_class_method() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let source = r#"
export function routes(router) {
  router.get('/roles', UserController.getRoles);
}
"#;
    let result = extract_with_seed(&[("src/routes/user.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /roles",
      "fn:src/controllers/user.ts#UserController.getRoles"
    ));
  }

  #[test]
  fn cjs_require_member_handler() {
    let seed = vec![seed_fn(
      "fn:controllers/home.js#index",
      "index",
      "controllers/home.js",
    )];
    let result = extract_with_seed(
      &[
        (
          "app.js",
          "const homeController = require('./controllers/home');\nfunction mount(app) { app.get('/', homeController.index); }\n",
        ),
        ("controllers/home.js", "exports.index = function () {}\n"),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:GET /",
      "fn:controllers/home.js#index"
    ));
  }

  #[test]
  fn skips_non_literal_path() {
    let seed = vec![seed_fn("fn:src/a.ts#getUsers", "getUsers", "src/a.ts")];
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function getUsers() {}\nexport function mount(app, path) { app.get(path, getUsers); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn inline_handler_gets_synthetic_fn() {
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function mount(app) { app.get('/users', (req, res) => {}); }",
      )],
      &[],
    );
    let id = "fn:src/a.ts#GET /users";
    assert!(result.nodes.iter().any(|n| n.id == id));
    assert!(handles(&result, "route:GET /users", id));
  }

  #[test]
  fn middleware_before_inline_handler_is_not_the_handler() {
    let seed = vec![seed_fn(
      "fn:src/mw.ts#checkAccess",
      "checkAccess",
      "src/mw.ts",
    )];
    let result = extract_with_seed(
      &[(
        "src/routes.ts",
        "export function routes(router) {\n  router.post('/job/:id', checkAccess, async (req, res) => { res.end(); });\n}\n",
      )],
      &seed,
    );
    let id = "fn:src/routes.ts#POST /job/:id";
    assert!(handles(&result, "route:POST /job/:id", id));
    assert!(!result
      .edges
      .iter()
      .any(|e| e.kind == "HANDLES" && e.dst == "fn:src/mw.ts#checkAccess"));
  }

  #[test]
  fn unresolved_handler_keeps_the_route_without_handles() {
    // The endpoint is a contract: an unresolved handler is a `no_handler`
    // coverage hole, not a reason to hide the route from the graph.
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function getUsers() {}\nexport function mount(app) { app.get('/users', getUsers); }",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "route:GET /users"));
    assert!(result.edges.is_empty());
  }

  #[test]
  fn skips_app_use() {
    let seed = vec![seed_fn("fn:src/a.ts#auth", "auth", "src/a.ts")];
    let result = extract_with_seed(
      &[(
        "src/a.ts",
        "export function auth() {}\nexport function mount(app) { app.use('/users', auth); }",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn all_method_and_unresolved_factory_handler_keep_the_route() {
    let result = extract_with_seed(
      &[(
        "src/routes.ts",
        r#"
import {Router} from 'express';
const router = Router();
const check = (perm: string) => (req: any, res: any) => {};
router.all('/vm/check-request', check('ALL /vm/check-request'), handler);
router.get('/archive/:id', wrapMiddleware(), makeHandler(TYPES.VCS));
"#,
      )],
      &[],
    );
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "route:ALL /vm/check-request"));
    assert!(
      result
        .nodes
        .iter()
        .any(|n| n.id == "route:GET /archive/:id"),
      "a route with a factory handler must stay visible"
    );
    assert!(
      result.edges.is_empty(),
      "unresolved handlers get no HANDLES"
    );
  }

  #[test]
  fn named_import_beats_an_ambiguous_global_name() {
    // Two modules export `downloadLog`; the import says which one the route uses.
    let seed = vec![
      seed_fn(
        "fn:src/routes/download-log.ts#downloadLog",
        "downloadLog",
        "src/routes/download-log.ts",
      ),
      seed_fn(
        "fn:src/other/panellog.ts#downloadLog",
        "downloadLog",
        "src/other/panellog.ts",
      ),
    ];
    let files = [
      (
        "src/routes/index.ts",
        r#"
import {Router} from 'express';
import {downloadLog} from './download-log';
const router = Router();
router.get('/jobs/:id/log', downloadLog);
"#,
      ),
      (
        "src/routes/download-log.ts",
        "export const downloadLog = async (req: any, res: any) => {};",
      ),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(handles(
      &result,
      "route:GET /jobs/:id/log",
      "fn:src/routes/download-log.ts#downloadLog"
    ));
  }

  #[test]
  fn controller_object_method_resolves_through_the_import() {
    let seed = vec![seed_fn(
      "fn:src/routes/ads.controller.js#getConfig",
      "getConfig",
      "src/routes/ads.controller.js",
    )];
    let files = [
      (
        "src/routes/index.js",
        r#"
const express = require('express');
const controller = require('./ads.controller');
const router = express.Router();
router.get('/getConfig', controller.getConfig);
"#,
      ),
      (
        "src/routes/ads.controller.js",
        "module.exports = { async getConfig(req, res) {} };",
      ),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(handles(
      &result,
      "route:GET /getConfig",
      "fn:src/routes/ads.controller.js#getConfig"
    ));
  }

  #[test]
  fn named_import_object_method_resolves() {
    let seed = vec![seed_fn(
      "fn:src/routes/settings/settings.controller.ts#systemSettingsController.getSystemSettings",
      "systemSettingsController.getSystemSettings",
      "src/routes/settings/settings.controller.ts",
    )];
    let files = [
      (
        "src/routes/settings/index.ts",
        r#"
import {Router} from 'express';
import {systemSettingsController} from './settings.controller';
const router = Router();
router.get('/', systemSettingsController.getSystemSettings);
"#,
      ),
      (
        "src/routes/settings/settings.controller.ts",
        "export const systemSettingsController = { async getSystemSettings(req: any) {} };",
      ),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(handles(
      &result,
      "route:GET /",
      "fn:src/routes/settings/settings.controller.ts#systemSettingsController.getSystemSettings"
    ));
  }

  #[test]
  fn new_expression_router_is_recognized() {
    let seed = vec![seed_fn("fn:src/v1/ping.ts#ping", "ping", "src/v1/ping.ts")];
    let files = [
      (
        "src/app.ts",
        r#"
const express = require('express')
const router = new express.Router()
router.use('/v1', require('./v1'))
module.exports = router
"#,
      ),
      (
        "src/v1/index.ts",
        r#"
const express = require('express')
const { ping } = require('./ping')
const router = new express.Router()
router.get('/ping', ping)
module.exports = router
"#,
      ),
      ("src/v1/ping.ts", "export function ping() {}\n"),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(
      handles(&result, "route:GET /v1/ping", "fn:src/v1/ping.ts#ping"),
      "nodes={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()
    );
  }

  #[test]
  fn inline_require_mount_prefixes_path() {
    let seed = vec![seed_fn(
      "fn:src/auth/login.ts#login",
      "login",
      "src/auth/login.ts",
    )];
    let files = [
      (
        "src/app.ts",
        r#"
const express = require('express')
const router = express.Router()
router.use('/auth', require('./auth'))
module.exports = router
"#,
      ),
      (
        "src/auth/index.ts",
        r#"
const express = require('express')
const { login } = require('./login')
const router = express.Router()
router.post('/login', login)
module.exports = router
"#,
      ),
      ("src/auth/login.ts", "export function login() {}\n"),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(
      handles(
        &result,
        "route:POST /auth/login",
        "fn:src/auth/login.ts#login"
      ),
      "nodes={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()
    );
  }

  #[test]
  fn inline_app_use_registers_called_middleware() {
    let seed = vec![
      seed_fn("fn:src/auth.js#default", "default", "src/auth.js"),
      seed_fn("fn:src/users.ts#getUsers", "getUsers", "src/users.ts"),
    ];
    let files = [
      (
        "src/server.ts",
        r#"
const express = require('express')
const routes = require('./routes')
const auth = require('./auth')()
const app = express()
app.use(async (req, res, next) => { auth(req, res, next) })
app.use(routes)
"#,
      ),
      (
        "src/routes.ts",
        r#"
const express = require('express')
const { getUsers } = require('./users')
const router = express.Router()
router.get('/users', getUsers)
module.exports = router
"#,
      ),
      (
        "src/auth.js",
        "module.exports = () => (req, res, next) => next()\n",
      ),
      ("src/users.ts", "export function getUsers() {}\n"),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(
      result.edges.iter().any(|e| {
        e.kind == "CALLS" && e.src == "route:GET /users" && e.dst == "fn:src/auth.js#default"
      }),
      "edges={:?}",
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn app_middleware_reaches_mounted_routes() {
    let seed = vec![
      seed_fn("fn:src/auth.ts#auth", "auth", "src/auth.ts"),
      seed_fn("fn:src/users.ts#getUsers", "getUsers", "src/users.ts"),
    ];
    let files = [
      (
        "src/server.ts",
        r#"
const express = require('express')
const routes = require('./routes')
const { auth } = require('./auth')
const app = express()
app.use(auth)
app.use(routes)
"#,
      ),
      (
        "src/routes.ts",
        r#"
const express = require('express')
const { getUsers } = require('./users')
const router = express.Router()
router.get('/users', getUsers)
module.exports = router
"#,
      ),
      (
        "src/auth.ts",
        "export function auth(req, res, next) { next() }\n",
      ),
      ("src/users.ts", "export function getUsers() {}\n"),
    ];
    let result = extract_with_seed(&files, &seed);
    assert!(
      result.edges.iter().any(|e| {
        e.kind == "CALLS" && e.src == "route:GET /users" && e.dst == "fn:src/auth.ts#auth"
      }),
      "edges={:?}",
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn same_file_mount_prefixes_path() {
    let seed = vec![seed_fn("fn:src/app.ts#getRoles", "getRoles", "src/app.ts")];
    let source = r#"
import { Router } from 'express'
export function getRoles() {}
const r = Router()
r.get('/roles', getRoles)
export function mount(app) {
  app.use('/user', r)
}
"#;
    let result = extract_with_seed(&[("src/app.ts", source)], &seed);
    assert!(
      handles(&result, "route:GET /user/roles", "fn:src/app.ts#getRoles"),
      "nodes={:?} edges={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /roles"));
  }

  #[test]
  fn unmounted_router_keeps_literal_path() {
    let seed = vec![seed_fn(
      "fn:src/routes/user/index.ts#getRoles",
      "getRoles",
      "src/routes/user/index.ts",
    )];
    let source = r#"
const router = express.Router()
export function getRoles() {}
router.get('/roles', getRoles)
export default router
"#;
    let result = extract_with_seed(&[("src/routes/user/index.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /roles",
      "fn:src/routes/user/index.ts#getRoles"
    ));
  }

  #[test]
  fn nested_default_import_mount() {
    let seed = vec![seed_fn(
      "fn:src/controllers/user.ts#UserController.getRoles",
      "UserController.getRoles",
      "src/controllers/user.ts",
    )];
    let user = r#"
import express from 'express'
const router = express.Router()
router.get('/roles', wrapper(UserController.getRoles))
export default router
"#;
    let routes = r#"
import { Router } from 'express'
import user from './user'
const router = Router()
router.use('/user', user)
export default router
"#;
    let app = r#"
import routes from './routes'
export function main(app) {
  app.use('/v0', routes)
}
"#;
    let result = extract_with_seed(
      &[
        ("src/routes/user/index.ts", user),
        ("src/routes/index.ts", routes),
        ("src/index.ts", app),
      ],
      &seed,
    );
    assert!(
      handles(
        &result,
        "route:GET /v0/user/roles",
        "fn:src/controllers/user.ts#UserController.getRoles"
      ),
      "nodes={:?} edges={:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /roles"));
    assert!(!result.nodes.iter().any(|n| n.id == "route:GET /user/roles"));
  }
}
