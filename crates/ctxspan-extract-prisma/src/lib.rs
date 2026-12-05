mod ids;
mod parse;
mod schema;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{column_id, table_id};
use crate::parse::{is_prisma_file, is_ts_file, parse_source};
use crate::schema::{parse_schema, PrismaModel};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;
pub const CONFIDENCE_SCHEMA: f32 = 0.95;
/// `select`/`include`: the field is named literally and returned to the client.
pub const CONFIDENCE_FIELD_PROJECTION: f32 = 0.85;
/// `data`/`create`/`update`: matches the table-level WRITES confidence.
pub const CONFIDENCE_FIELD_WRITE: f32 = 0.85;
/// `where`/`orderBy`/`having`/`by`/`cursor`/`distinct`: proves participation, not read value.
pub const CONFIDENCE_FIELD_FILTER: f32 = 0.75;

/// Relation hops from the root arguments; stops `posts.comments.author.profile`.
const MAX_FIELD_DEPTH: usize = 4;

const READ_METHODS: &[&str] = &[
  "findMany",
  "findUnique",
  "findFirst",
  "findUniqueOrThrow",
  "findFirstOrThrow",
  "count",
  "aggregate",
  "groupBy",
];
const WRITE_METHODS: &[&str] = &[
  "create",
  "createMany",
  "createManyAndReturn",
  "update",
  "updateMany",
  "updateManyAndReturn",
  "upsert",
  "delete",
  "deleteMany",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct PrismaExtractor;

impl Extractor for PrismaExtractor {
  fn name(&self) -> &str {
    "prisma"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_prisma_file(path) || is_ts_file(path))
      .cloned()
      .collect()
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let known_fn_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .map(|n| n.id.clone())
      .collect();
    let field_level = ctx.options.bool("prisma", "field_level", true);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    let prisma_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_prisma_file(relative))
      .cloned()
      .collect();
    let schema_parts = ctx.map_files(&prisma_files, |_, relative| {
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let mut models = Vec::new();
      let mut nodes = Vec::new();
      let mut edges = Vec::new();
      for model in parse_schema(&source) {
        emit_model(&model, &file_path, &mut nodes, &mut edges);
        models.push(model);
      }
      Ok((models, nodes, edges))
    })?;
    let mut models = Vec::new();
    for (part_models, part_nodes, part_edges) in schema_parts {
      models.extend(part_models);
      nodes.extend(part_nodes);
      edges.extend(part_edges);
    }

    let mut delegate_to_table: HashMap<String, String> = HashMap::new();
    for model in &models {
      let id = table_id(&model.schema, &model.table);
      match delegate_to_table.get(&model.client) {
        None => {
          delegate_to_table.insert(model.client.clone(), id);
        }
        Some(old) if old == &id => {}
        Some(_) => {
          delegate_to_table.insert(model.client.clone(), String::new());
        }
      }
    }
    delegate_to_table.retain(|_, v| !v.is_empty());

    // Column edges need the model behind the table id. First model wins on the
    // (already ambiguous) case of two models mapping to one table.
    let mut table_to_model: HashMap<String, &PrismaModel> = HashMap::new();
    let mut models_by_name: HashMap<String, &PrismaModel> = HashMap::new();
    for model in &models {
      table_to_model
        .entry(table_id(&model.schema, &model.table))
        .or_insert(model);
      models_by_name.entry(model.name.clone()).or_insert(model);
    }

    let ts_files: Vec<std::path::PathBuf> = ctx
      .files
      .iter()
      .filter(|relative| is_ts_file(relative))
      .cloned()
      .collect();
    let parsed: Vec<(String, String, tree_sitter::Tree)> =
      ctx.map_files(&ts_files, |_, relative| {
        let absolute = repo_root.join(relative);
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let file_path = relative.to_string_lossy().replace('\\', "/");
        let tree = parse_source(&source, &file_path)?;
        Ok((file_path, source, tree))
      })?;
    for (file_path, source, tree) in &parsed {
      collect_accesses(
        tree.root_node(),
        &source,
        &file_path,
        &delegate_to_table,
        &table_to_model,
        &models_by_name,
        &known_fn_ids,
        field_level,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn emit_model(model: &PrismaModel, file_path: &str, nodes: &mut Vec<Node>, edges: &mut Vec<Edge>) {
  let tid = table_id(&model.schema, &model.table);
  push_node(
    nodes,
    Node {
      id: tid.clone(),
      kind: "table".to_owned(),
      name: Some(model.table.clone()),
      path: Some(file_path.to_owned()),

      line: None,
    },
  );
  for col in &model.columns {
    let cid = column_id(&model.schema, &model.table, col);
    push_node(
      nodes,
      Node {
        id: cid.clone(),
        kind: "column".to_owned(),
        name: Some(col.clone()),
        path: Some(file_path.to_owned()),

        line: None,
      },
    );
    push_edge(edges, &tid, &cid, "CONTAINS", CONFIDENCE_SCHEMA, None);
  }
}

#[allow(clippy::too_many_arguments)]
fn collect_accesses(
  node: TsNode,
  source: &str,
  file_path: &str,
  delegate_to_table: &HashMap<String, String>,
  table_to_model: &HashMap<String, &PrismaModel>,
  models_by_name: &HashMap<String, &PrismaModel>,
  known_fn_ids: &HashSet<String>,
  field_level: bool,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some(site) = prisma_access(node, source, delegate_to_table) {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        let confidence = if site.edge == "READS" {
          CONFIDENCE_READS
        } else {
          CONFIDENCE_WRITES
        };
        let at = Some((file_path, line_number(node.start_position().row)));
        push_edge(edges, &caller_id, &site.table_id, site.edge, confidence, at);

        if let Some(model) = table_to_model.get(&site.table_id) {
          if field_level {
            for hit in field_hits(site.args, model, models_by_name, source) {
              bump_confidence(
                edges,
                &caller_id,
                &hit.column_id,
                hit.edge,
                hit.confidence,
                at,
              );
            }
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_accesses(
      node.named_child(i).unwrap(),
      source,
      file_path,
      delegate_to_table,
      table_to_model,
      models_by_name,
      known_fn_ids,
      field_level,
      edges,
    );
  }
}

struct PrismaSite<'a> {
  table_id: String,
  edge: &'static str,
  /// Call arguments; `None` when there is nothing to inspect.
  args: Option<TsNode<'a>>,
}

fn prisma_access<'a>(
  node: TsNode<'a>,
  source: &str,
  delegate_to_table: &HashMap<String, String>,
) -> Option<PrismaSite<'a>> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  let edge = if READ_METHODS.contains(&method.as_str()) {
    "READS"
  } else if WRITE_METHODS.contains(&method.as_str()) {
    "WRITES"
  } else {
    return None;
  };
  let object = function.child_by_field_name("object")?;
  if object.kind() != "member_expression" {
    return None;
  }
  let delegate = object
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  let table_id = delegate_to_table.get(&delegate)?.clone();
  Some(PrismaSite {
    table_id,
    edge,
    args: node.child_by_field_name("arguments"),
  })
}

// ---------------------------------------------------------------------------
// Field-level arguments
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
  /// `select` / `include`: only `field: true` counts; relations recurse.
  Select,
  /// `where` / `having` / `cursor`: logical operators recurse.
  Where,
  /// `orderBy`: field keys, arrays of objects.
  OrderBy,
  /// `data` / `create` / `update`.
  Data,
  /// `by` / `distinct`: arrays or single string literals.
  FieldList,
}

struct FieldHit {
  column_id: String,
  edge: &'static str,
  confidence: f32,
}

/// Walk one client-call argument object and collect `column:` hits.
///
/// The single gate is "the key must be a scalar/enum field of the model":
/// `{ nope: true }`, `{ connect: … }`, `{ contains: … }` and computed/spread
/// keys are silently skipped, and the table-level edge stays untouched.
/// Without an explicit `select`/`where`/`data` no columns are emitted (S6):
/// `findMany()` reads the row, not a field.
fn field_hits(
  args: Option<TsNode>,
  model: &PrismaModel,
  models: &HashMap<String, &PrismaModel>,
  source: &str,
) -> Vec<FieldHit> {
  let mut out = Vec::new();
  let Some(args) = args else {
    return out;
  };
  let Some(root) = (0..args.named_child_count())
    .filter_map(|i| args.named_child(i))
    .find(|child| child.kind() == "object")
  else {
    return out;
  };
  let walker = Walker {
    source,
    models,
    depth: 0,
  };
  for i in 0..root.named_child_count() {
    let Some(child) = root.named_child(i) else {
      continue;
    };
    if child.kind() != "pair" {
      continue;
    }
    let Some(key) = pair_key(child, source) else {
      continue;
    };
    let Some(value) = child.child_by_field_name("value") else {
      continue;
    };
    match key.as_str() {
      "select" | "include" => walker.visit(value, Mode::Select, model, &mut out),
      "where" | "having" | "cursor" => walker.visit(value, Mode::Where, model, &mut out),
      "orderBy" => walker.visit(value, Mode::OrderBy, model, &mut out),
      "data" | "create" | "update" => walker.visit(value, Mode::Data, model, &mut out),
      "by" | "distinct" => walker.visit(value, Mode::FieldList, model, &mut out),
      _ => {}
    }
  }
  out
}

struct Walker<'a> {
  source: &'a str,
  models: &'a HashMap<String, &'a PrismaModel>,
  /// Relation hops from the root arguments.
  depth: usize,
}

impl Walker<'_> {
  fn visit(&self, node: TsNode, mode: Mode, model: &PrismaModel, out: &mut Vec<FieldHit>) {
    match node.kind() {
      "object" => {
        for i in 0..node.named_child_count() {
          let Some(child) = node.named_child(i) else {
            continue;
          };
          match child.kind() {
            "pair" => {
              let Some(key) = pair_key(child, self.source) else {
                continue;
              };
              let value = child.child_by_field_name("value");
              self.resolve(&key, value, mode, model, out);
            }
            "shorthand_property_identifier" => {
              let key = node_text(child, self.source);
              self.resolve(&key, None, mode, model, out);
            }
            // `...dto` and computed keys are an unknown remainder, not a guess.
            _ => {}
          }
        }
      }
      "array" => {
        for i in 0..node.named_child_count() {
          let Some(child) = node.named_child(i) else {
            continue;
          };
          if mode == Mode::FieldList && child.kind() == "string" {
            if let Some(key) = string_literal_text(child, self.source) {
              self.field(&key, None, mode, model, out);
            }
            continue;
          }
          self.visit(child, mode, model, out);
        }
      }
      _ => {}
    }
  }

  fn resolve(
    &self,
    key: &str,
    value: Option<TsNode>,
    mode: Mode,
    model: &PrismaModel,
    out: &mut Vec<FieldHit>,
  ) {
    if model.column_of(key).is_some() {
      self.field(key, value, mode, model, out);
      return;
    }
    if let Some(target_name) = model.relation_target(key) {
      if mode == Mode::FieldList {
        return;
      }
      let Some(target) = self.models.get(target_name) else {
        return;
      };
      let Some(value) = value else {
        return;
      };
      // `include: { posts: true }` names a relation, not a field.
      if !matches!(value.kind(), "object" | "array") {
        return;
      }
      if self.depth + 1 > MAX_FIELD_DEPTH {
        return;
      }
      let child = Walker {
        source: self.source,
        models: self.models,
        depth: self.depth + 1,
      };
      child.visit(value, mode, target, out);
      return;
    }
    let Some(value) = value else {
      return;
    };
    match mode {
      Mode::Where | Mode::OrderBy if matches!(key, "AND" | "OR" | "NOT") => {
        if matches!(value.kind(), "object" | "array") {
          self.visit(value, mode, model, out);
        }
      }
      Mode::Where if matches!(key, "some" | "every" | "none" | "is" | "isNot") => {
        if matches!(value.kind(), "object" | "array") {
          self.visit(value, Mode::Where, model, out);
        }
      }
      // Relation arguments: `{ posts: { select: { title: true } } }`.
      Mode::Select if matches!(key, "select" | "include") && value.kind() == "object" => {
        self.visit(value, Mode::Select, model, out);
      }
      _ => {}
    }
  }

  fn field(
    &self,
    key: &str,
    value: Option<TsNode>,
    mode: Mode,
    model: &PrismaModel,
    out: &mut Vec<FieldHit>,
  ) {
    let Some(column) = model.column_of(key) else {
      return;
    };
    match mode {
      // S5: only `f: true` is a projection; `false`, a variable or a fragment is not.
      Mode::Select => {
        let Some(value) = value else {
          return;
        };
        if value.kind() != "true" {
          return;
        }
      }
      // S6: `undefined` means "not filtered".
      Mode::Where | Mode::OrderBy | Mode::Data => {
        if let Some(value) = value {
          if is_undefined(value, self.source) {
            return;
          }
        }
      }
      Mode::FieldList => {}
    }
    let confidence = match mode {
      Mode::Select => {
        if self.depth == 0 {
          CONFIDENCE_FIELD_PROJECTION
        } else {
          CONFIDENCE_FIELD_FILTER
        }
      }
      Mode::Data => CONFIDENCE_FIELD_WRITE,
      _ => CONFIDENCE_FIELD_FILTER,
    };
    let edge = if mode == Mode::Data {
      "WRITES"
    } else {
      "READS"
    };
    out.push(FieldHit {
      column_id: column_id(&model.schema, &model.table, column),
      edge,
      confidence,
    });
  }
}

fn is_undefined(node: TsNode, source: &str) -> bool {
  node.kind() == "undefined"
    || (node.kind() == "identifier" && node_text(node, source) == "undefined")
}

fn pair_key(pair: TsNode, source: &str) -> Option<String> {
  let key = pair.child_by_field_name("key")?;
  match key.kind() {
    "property_identifier" | "shorthand_property_identifier" => Some(node_text(key, source)),
    "string" => string_literal_text(key, source),
    _ => None,
  }
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "string" => {
      if node.named_child_count() > 0 {
        let mut parts = String::new();
        for i in 0..node.named_child_count() {
          let child = node.named_child(i)?;
          if child.kind() == "string_fragment" || child.kind() == "escape_sequence" {
            parts.push_str(&node_text(child, source));
          }
        }
        if !parts.is_empty() {
          return Some(parts);
        }
      }
      Some(unquote(&node_text(node, source)))
    }
    "template_string" => {
      for i in 0..node.named_child_count() {
        if node.named_child(i)?.kind() == "template_substitution" {
          return None;
        }
      }
      let text = unquote(&node_text(node, source));
      if text.is_empty() {
        None
      } else {
        Some(text)
      }
    }
    _ => None,
  }
}

fn unquote(s: &str) -> String {
  let s = s.trim();
  if s.len() >= 2 {
    let bytes = s.as_bytes();
    let quote = bytes[0];
    if (quote == b'"' || quote == b'\'' || quote == b'`') && bytes[s.len() - 1] == quote {
      return s[1..s.len() - 1].to_owned();
    }
  }
  s.to_owned()
}

fn enclosing_fn_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        let name = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))?;
        let id = fn_id(file_path, &name);
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      "method_definition" => {
        let method_name = node
          .child_by_field_name("name")
          .map(|n| node_text(n, source))?;
        if method_name == "constructor" {
          continue;
        }
        if let Some(class_node) = node
          .parent()
          .and_then(|p| p.parent())
          .filter(|p| p.kind() == "class_declaration")
        {
          if let Some(class_name) = class_node
            .child_by_field_name("name")
            .map(|n| node_text(n, source))
          {
            let id = fn_id(file_path, &format!("{class_name}.{method_name}"));
            if known_fn_ids.contains(&id) {
              return Some(id);
            }
          }
        }
        let id = fn_id(file_path, &method_name);
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      _ => {}
    }
  }
  None
}

fn fn_id(file_path: &str, name: &str) -> String {
  format!("fn:{file_path}#{name}")
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if nodes.iter().any(|n| n.id == node.id) {
    return;
  }
  nodes.push(node);
}

fn push_edge(
  edges: &mut Vec<Edge>,
  src: &str,
  dst: &str,
  kind: &str,
  confidence: f32,
  observed: Option<(&str, u32)>,
) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  let mut edge = Edge::new(src, dst, kind, confidence);
  if let Some((path, line)) = observed {
    edge = edge.observed(path, line);
  }
  edges.push(edge);
}

/// Same `(src, dst, kind)` keeps the strongest evidence: `select` 0.85 beats `where` 0.75.
fn bump_confidence(
  edges: &mut Vec<Edge>,
  src: &str,
  dst: &str,
  kind: &str,
  confidence: f32,
  observed: Option<(&str, u32)>,
) {
  if let Some(edge) = edges
    .iter_mut()
    .find(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    if confidence > edge.confidence {
      edge.confidence = confidence;
    }
    return;
  }
  push_edge(edges, src, dst, kind, confidence, observed);
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed_fns: &[&str]) -> ExtractResult {
    extract_with_seed_and_options(files, seed_fns, ctxspan_core::ExtractOptions::default())
  }

  fn extract_with_seed_and_options(
    files: &[(&str, &str)],
    seed_fns: &[&str],
    options: ctxspan_core::ExtractOptions,
  ) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-prisma-extract-{}-{}",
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

    let seed_nodes = seed_fns
      .iter()
      .map(|id| Node {
        id: (*id).to_owned(),
        kind: "fn".to_owned(),
        name: None,
        path: None,

        line: None,
      })
      .collect();

    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed_nodes,
      Vec::new(),
    )
    .with_options(options);
    let result = PrismaExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn schema_tables_and_contains() {
    let result = extract_with_seed(
      &[(
        "prisma/schema.prisma",
        "model User {\n  id Int @id\n  email String\n  @@map(\"users\")\n}\n",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.email"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONTAINS" && e.src == "table:public.users" && e.dst == "column:public.users.email"
    }));
  }

  #[test]
  fn find_many_reads_and_create_writes() {
    let result = extract_with_seed(
      &[
        (
          "prisma/schema.prisma",
          "model User {\n  id Int @id\n  email String\n  @@map(\"users\")\n}\n",
        ),
        (
          "src/users.ts",
          "export async function listUsers(prisma) { return prisma.user.findMany(); }\nexport async function createUser(prisma) { return prisma.user.create({ data: { email: 'a@b.c' } }); }\n",
        ),
      ],
      &[
        "fn:src/users.ts#listUsers",
        "fn:src/users.ts#createUser",
      ],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/users.ts#listUsers"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_READS).abs() < f32::EPSILON
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:src/users.ts#createUser"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_WRITES).abs() < f32::EPSILON
    }));
  }

  #[test]
  fn this_prisma_delegate() {
    let result = extract_with_seed(
      &[
        (
          "prisma/schema.prisma",
          "model User {\n  id Int @id\n  @@map(\"users\")\n}\n",
        ),
        (
          "src/user.service.ts",
          "export class UserService {\n  async list() { return this.prisma.user.findMany(); }\n}",
        ),
      ],
      &["fn:src/user.service.ts#UserService.list"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/user.service.ts#UserService.list"
        && e.dst == "table:public.users"
    }));
  }

  #[test]
  fn skips_unknown_delegate() {
    let result = extract_with_seed(
      &[
        (
          "prisma/schema.prisma",
          "model User {\n  id Int @id\n  @@map(\"users\")\n}\n",
        ),
        (
          "src/users.ts",
          "export async function list(prisma) { return prisma.order.findMany(); }\n",
        ),
      ],
      &["fn:src/users.ts#list"],
    );
    assert!(!result.edges.iter().any(|e| e.kind == "READS"));
  }

  #[test]
  fn skips_relation_field() {
    let result = extract_with_seed(
      &[(
        "prisma/schema.prisma",
        "model User {\n  id Int @id\n  posts Post[]\n  @@map(\"users\")\n}\nmodel Post {\n  id Int @id\n  user User @relation(fields: [userId], references: [id])\n  userId Int\n  @@map(\"posts\")\n}\n",
      )],
      &[],
    );
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.posts"));
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.posts.user"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.posts.userId"));
  }

  const SCHEMA: &str = "model User {\n  id Int @id\n  email String @map(\"email_address\")\n  name String\n  posts Post[]\n  @@map(\"users\")\n}\nmodel Post {\n  id Int @id\n  title String\n  user User @relation(fields: [userId], references: [id])\n  userId Int\n  @@map(\"posts\")\n}\n";

  fn column_edges(result: &ExtractResult, src: &str, kind: &str) -> Vec<(String, f32)> {
    result
      .edges
      .iter()
      .filter(|e| e.src == src && e.kind == kind && e.dst.starts_with("column:"))
      .map(|e| (e.dst.clone(), e.confidence))
      .collect()
  }

  fn ts_extract(call: &str, seed_fns: &[&str]) -> ExtractResult {
    let body = format!("export async function run(prisma) {{ return {call}; }}\n");
    extract_with_seed(
      &[("prisma/schema.prisma", SCHEMA), ("src/users.ts", &body)],
      seed_fns,
    )
  }

  #[test]
  fn select_reads_column() {
    let result = ts_extract(
      "prisma.user.findMany({ select: { email: true } })",
      &["fn:src/users.ts#run"],
    );
    let edges = column_edges(&result, "fn:src/users.ts#run", "READS");
    assert_eq!(
      edges,
      vec![("column:public.users.email_address".to_owned(), 0.85)]
    );
  }

  #[test]
  fn select_false_and_non_boolean_skipped() {
    let result = ts_extract(
      "prisma.user.findMany({ select: { email: false, name: fields.name } })",
      &["fn:src/users.ts#run"],
    );
    assert!(column_edges(&result, "fn:src/users.ts#run", "READS").is_empty());
  }

  #[test]
  fn where_and_orderby_read_columns() {
    let result = ts_extract(
      "prisma.user.findMany({ where: { email: { contains: '@' } }, orderBy: { name: 'asc' } })",
      &["fn:src/users.ts#run"],
    );
    let mut edges = column_edges(&result, "fn:src/users.ts#run", "READS");
    edges.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
      edges,
      vec![
        ("column:public.users.email_address".to_owned(), 0.75),
        ("column:public.users.name".to_owned(), 0.75),
      ]
    );
    assert!(!edges.iter().any(|(id, _)| id.ends_with(".contains")));
  }

  #[test]
  fn where_logical_operators_recurse() {
    let result = ts_extract(
      "prisma.user.findMany({ where: { OR: [{ email: 'a' }, { name: 'b' }] } })",
      &["fn:src/users.ts#run"],
    );
    let mut edges = column_edges(&result, "fn:src/users.ts#run", "READS");
    edges.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
      edges,
      vec![
        ("column:public.users.email_address".to_owned(), 0.75),
        ("column:public.users.name".to_owned(), 0.75),
      ]
    );
  }

  #[test]
  fn data_writes_columns() {
    let create = ts_extract(
      "prisma.user.create({ data: { email: 'a@b.c', name: 'A' } })",
      &["fn:src/users.ts#run"],
    );
    let mut writes = column_edges(&create, "fn:src/users.ts#run", "WRITES");
    writes.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
      writes,
      vec![
        ("column:public.users.email_address".to_owned(), 0.85),
        ("column:public.users.name".to_owned(), 0.85),
      ]
    );

    let update = ts_extract(
      "prisma.user.update({ where: { id: 1 }, data: { name: 'B' } })",
      &["fn:src/users.ts#run"],
    );
    assert_eq!(
      column_edges(&update, "fn:src/users.ts#run", "WRITES"),
      vec![("column:public.users.name".to_owned(), 0.85)]
    );
    assert_eq!(
      column_edges(&update, "fn:src/users.ts#run", "READS"),
      vec![("column:public.users.id".to_owned(), 0.75)]
    );

    let upsert = ts_extract(
      "prisma.user.upsert({ where: { id: 1 }, create: { email: 'a', name: 'A' }, update: { name: 'B' } })",
      &["fn:src/users.ts#run"],
    );
    let mut writes = column_edges(&upsert, "fn:src/users.ts#run", "WRITES");
    writes.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
      writes,
      vec![
        ("column:public.users.email_address".to_owned(), 0.85),
        ("column:public.users.name".to_owned(), 0.85),
      ]
    );
  }

  #[test]
  fn nested_relation_select_maps_target_model() {
    let result = ts_extract(
      "prisma.user.findMany({ select: { email: true, posts: { select: { title: true } } } })",
      &["fn:src/users.ts#run"],
    );
    let mut edges = column_edges(&result, "fn:src/users.ts#run", "READS");
    edges.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
      edges,
      vec![
        ("column:public.posts.title".to_owned(), 0.75),
        ("column:public.users.email_address".to_owned(), 0.85),
      ]
    );
  }

  #[test]
  fn dynamic_select_emits_table_only() {
    let result = ts_extract(
      "prisma.user.findMany({ select: fields })",
      &["fn:src/users.ts#run"],
    );
    assert!(result.edges.iter().any(|e| {
      e.src == "fn:src/users.ts#run"
        && e.dst == "table:public.users"
        && e.kind == "READS"
        && (e.confidence - CONFIDENCE_READS).abs() < f32::EPSILON
    }));
    assert!(column_edges(&result, "fn:src/users.ts#run", "READS").is_empty());
  }

  #[test]
  fn spread_and_computed_keys_skipped() {
    let spread = ts_extract(
      "prisma.user.create({ data: { ...dto } })",
      &["fn:src/users.ts#run"],
    );
    assert!(column_edges(&spread, "fn:src/users.ts#run", "WRITES").is_empty());
    assert!(spread
      .edges
      .iter()
      .any(|e| e.dst == "table:public.users" && e.kind == "WRITES"));

    let computed = ts_extract(
      "prisma.user.create({ data: { [key]: 1 } })",
      &["fn:src/users.ts#run"],
    );
    assert!(column_edges(&computed, "fn:src/users.ts#run", "WRITES").is_empty());
  }

  #[test]
  fn unknown_field_and_undefined_skipped() {
    let unknown = ts_extract(
      "prisma.user.findMany({ select: { nope: true } })",
      &["fn:src/users.ts#run"],
    );
    assert!(column_edges(&unknown, "fn:src/users.ts#run", "READS").is_empty());

    let undefined = ts_extract(
      "prisma.user.findMany({ where: { email: undefined } })",
      &["fn:src/users.ts#run"],
    );
    assert!(column_edges(&undefined, "fn:src/users.ts#run", "READS").is_empty());
  }

  #[test]
  fn nested_depth_is_bounded() {
    let schema = "model A {\n  id Int @id\n  b B[]\n  @@map(\"a\")\n}\nmodel B {\n  id Int @id\n  c C[]\n  @@map(\"b\")\n}\nmodel C {\n  id Int @id\n  d D[]\n  @@map(\"c\")\n}\nmodel D {\n  id Int @id\n  e E[]\n  @@map(\"d\")\n}\nmodel E {\n  id Int @id\n  label String\n  f F[]\n  @@map(\"e\")\n}\nmodel F {\n  id Int @id\n  g String\n  @@map(\"f\")\n}\n";
    let body = "export async function run(prisma) { return prisma.a.findMany({ select: { b: { select: { c: { select: { d: { select: { e: { select: { label: true, f: { select: { g: true } } } } } } } } } } } }); }\n";
    let result = extract_with_seed(
      &[("prisma/schema.prisma", schema), ("src/users.ts", body)],
      &["fn:src/users.ts#run"],
    );
    let edges = column_edges(&result, "fn:src/users.ts#run", "READS");
    assert!(edges.iter().any(|(id, _)| id == "column:public.e.label"));
    assert!(!edges.iter().any(|(id, _)| id == "column:public.f.g"));
  }

  #[test]
  fn select_and_where_same_field_keeps_higher_confidence() {
    let result = ts_extract(
      "prisma.user.findMany({ where: { email: 'a' }, select: { email: true } })",
      &["fn:src/users.ts#run"],
    );
    assert_eq!(
      column_edges(&result, "fn:src/users.ts#run", "READS"),
      vec![("column:public.users.email_address".to_owned(), 0.85)]
    );
  }

  #[test]
  fn field_level_false_emits_table_edges_only() {
    let options = ctxspan_core::ExtractOptions::from_config(&ctxspan_core::ExtractorsConfig {
      options: std::collections::BTreeMap::from([(
        "prisma".to_owned(),
        std::collections::BTreeMap::from([(
          "field_level".to_owned(),
          Some(ctxspan_core::OptionValue::Bool(false)),
        )]),
      )]),
      ..Default::default()
    });
    let body = "export async function run(prisma) { return prisma.user.findMany({ select: { email: true }, where: { name: 'a' } }); }\n";
    let result = extract_with_seed_and_options(
      &[("prisma/schema.prisma", SCHEMA), ("src/users.ts", body)],
      &["fn:src/users.ts#run"],
      options,
    );
    assert!(result
      .edges
      .iter()
      .any(|e| e.kind == "READS" && e.dst == "table:public.users"));
    assert!(column_edges(&result, "fn:src/users.ts#run", "READS").is_empty());
  }

  #[test]
  fn table_edge_unchanged_with_column_edges() {
    let body = "export async function list(prisma) { return prisma.user.findMany({ select: { email: true } }); }\nexport async function create(prisma) { return prisma.user.create({ data: { email: 'a' } }); }\n";
    let result = extract_with_seed(
      &[("prisma/schema.prisma", SCHEMA), ("src/users.ts", body)],
      &["fn:src/users.ts#list", "fn:src/users.ts#create"],
    );
    let table_read = result
      .edges
      .iter()
      .find(|e| e.src == "fn:src/users.ts#list" && e.dst == "table:public.users")
      .expect("table READS");
    assert_eq!(table_read.kind, "READS");
    assert!((table_read.confidence - CONFIDENCE_READS).abs() < f32::EPSILON);
    assert_eq!(table_read.source_path.as_deref(), Some("src/users.ts"));
    assert_eq!(table_read.source_line, Some(1));

    let table_write = result
      .edges
      .iter()
      .find(|e| e.src == "fn:src/users.ts#create" && e.dst == "table:public.users")
      .expect("table WRITES");
    assert_eq!(table_write.kind, "WRITES");
    assert!((table_write.confidence - CONFIDENCE_WRITES).abs() < f32::EPSILON);
    assert_eq!(table_write.source_line, Some(2));
  }
}
