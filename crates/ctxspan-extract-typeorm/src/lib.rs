mod ids;
mod parse;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{column_id, table_id};
use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;
pub const CONFIDENCE_SCHEMA: f32 = 0.95;
/// `select`: property returned to the client.
pub const CONFIDENCE_FIELD_PROJECTION: f32 = 0.85;
/// `save`/`insert`/`update`/`upsert`/`increment`: property written.
pub const CONFIDENCE_FIELD_WRITE: f32 = 0.85;
/// `where`/`order`/criteria: property participates in the query.
pub const CONFIDENCE_FIELD_FILTER: f32 = 0.75;

const READ_METHODS: &[&str] = &[
  "find",
  "findOne",
  "findOneBy",
  "findBy",
  "findAndCount",
  "findAndCountBy",
  "count",
  "countBy",
  "exist",
  "exists",
  "existsBy",
];
const WRITE_METHODS: &[&str] = &[
  "save",
  "insert",
  "update",
  "upsert",
  "delete",
  "remove",
  "softDelete",
  "restore",
  "increment",
  "decrement",
];
const COLUMN_DECORATORS: &[&str] = &[
  "Column",
  "PrimaryColumn",
  "PrimaryGeneratedColumn",
  "CreateDateColumn",
  "UpdateDateColumn",
  "DeleteDateColumn",
  "VersionColumn",
  "JoinColumn",
  "ObjectIdColumn",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct TypeOrmExtractor;

impl Extractor for TypeOrmExtractor {
  fn name(&self) -> &str {
    "typeorm"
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

    let known_fn_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .map(|n| n.id.clone())
      .collect();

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

    let mut class_to_table: HashMap<String, String> = HashMap::new();
    let mut class_to_columns: HashMap<String, ClassColumns> = HashMap::new();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_entities(
        tree.root_node(),
        source,
        file_path,
        &mut class_to_table,
        &mut class_to_columns,
        &mut nodes,
        &mut edges,
      );
    }

    let mut injects: HashMap<(String, String), HashMap<String, String>> = HashMap::new();
    for (file_path, source, tree) in &parsed {
      collect_inject_repos(tree.root_node(), source, file_path, &mut injects);
    }

    for (file_path, source, tree) in &parsed {
      collect_accesses(
        tree.root_node(),
        source,
        file_path,
        &class_to_table,
        &class_to_columns,
        &injects,
        &known_fn_ids,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

struct ClassColumns {
  schema: String,
  table: String,
  /// Entity property → database column (`@Column({ name })` or the property itself).
  by_field: HashMap<String, String>,
}

fn collect_entities(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_to_table: &mut HashMap<String, String>,
  class_to_columns: &mut HashMap<String, ClassColumns>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "class_declaration" {
    if let Some((class_name, schema, table)) = entity_from_class(node, source) {
      let id = table_id(&schema, &table);
      class_to_table.insert(class_name.clone(), id.clone());
      let table_line = entity_site_line(node, source);
      push_node(
        nodes,
        Node {
          id: id.clone(),
          kind: "table".to_owned(),
          name: Some(table.clone()),
          path: Some(file_path.to_owned()),
          line: Some(table_line),
        },
      );
      let mut by_field = HashMap::new();
      for decl in columns_from_class(node, source) {
        by_field.insert(decl.field, decl.column.clone());
        let cid = column_id(&schema, &table, &decl.column);
        push_node(
          nodes,
          Node {
            id: cid.clone(),
            kind: "column".to_owned(),
            name: Some(decl.column),
            path: Some(file_path.to_owned()),
            line: Some(decl.line),
          },
        );
        push_edge(edges, &id, &cid, "CONTAINS", CONFIDENCE_SCHEMA, None);
      }
      class_to_columns.insert(
        class_name,
        ClassColumns {
          schema,
          table,
          by_field,
        },
      );
    }
  }
  for i in 0..node.named_child_count() {
    collect_entities(
      node.named_child(i).unwrap(),
      source,
      file_path,
      class_to_table,
      class_to_columns,
      nodes,
      edges,
    );
  }
}

fn entity_from_class(class: TsNode, source: &str) -> Option<(String, String, String)> {
  let class_name = class
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())?;
  if let Some(spec) = entity_spec_from_decorators(class, source) {
    return Some(resolve_entity_spec(class_name, spec));
  }
  let parent = class.parent()?;
  if parent.kind() == "export_statement" {
    if let Some(spec) = entity_spec_from_decorators(parent, source) {
      return Some(resolve_entity_spec(class_name, spec));
    }
  }
  None
}

struct EntitySpec {
  name: Option<String>,
  schema: Option<String>,
}

fn resolve_entity_spec(class_name: String, spec: EntitySpec) -> (String, String, String) {
  let table = spec.name.unwrap_or_else(|| class_name.clone());
  let schema = spec.schema.unwrap_or_else(|| "public".to_owned());
  (class_name, schema, table)
}

fn entity_spec_from_decorators(node: TsNode, source: &str) -> Option<EntitySpec> {
  for decorator in iter_decorators(node) {
    if let Some(spec) = entity_spec_from_decorator(decorator, source) {
      return Some(spec);
    }
  }
  None
}

fn entity_spec_from_decorator(decorator: TsNode, source: &str) -> Option<EntitySpec> {
  let inner = decorator.named_child(0)?;
  match inner.kind() {
    "identifier" if node_text(inner, source) == "Entity" => Some(EntitySpec {
      name: None,
      schema: None,
    }),
    "call_expression" => {
      let function = inner.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => node_text(function.child_by_field_name("property")?, source),
        _ => return None,
      };
      if name != "Entity" {
        return None;
      }
      let args = inner.child_by_field_name("arguments")?;
      let first = args.named_child(0);
      match first {
        None => Some(EntitySpec {
          name: None,
          schema: None,
        }),
        Some(arg) => {
          if let Some(text) = string_literal_text(arg, source) {
            return Some(EntitySpec {
              name: Some(text),
              schema: None,
            });
          }
          if arg.kind() == "object" {
            return entity_spec_from_options(arg, source);
          }
          None
        }
      }
    }
    _ => None,
  }
}

fn entity_spec_from_options(object: TsNode, source: &str) -> Option<EntitySpec> {
  let name = object_prop_string(object, source, "name")?;
  let table_name = object_prop_string(object, source, "tableName")?;
  let schema = object_prop_string(object, source, "schema")?;
  Some(EntitySpec {
    name: name.or(table_name),
    schema,
  })
}

/// `None` — ключ есть, но не строковый литерал (skip entity). `Some(None)` — ключа нет.
fn object_prop_string(object: TsNode, source: &str, key: &str) -> Option<Option<String>> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    let Some(pair_key) = pair_key(child, source) else {
      continue;
    };
    if pair_key != key {
      continue;
    }
    let value = child.child_by_field_name("value")?;
    return match string_literal_text(value, source) {
      Some(text) => Some(Some(text)),
      None => None,
    };
  }
  Some(None)
}

fn entity_site_line(class: TsNode, source: &str) -> u32 {
  let mut sites = vec![class];
  if let Some(parent) = class.parent() {
    if parent.kind() == "export_statement" {
      sites.push(parent);
    }
  }
  for site in sites {
    for decorator in iter_decorators(site) {
      if let Some(line) = entity_decorator_line(decorator, source) {
        return line;
      }
    }
  }
  line_number(class.start_position().row)
}

fn entity_decorator_line(decorator: TsNode, source: &str) -> Option<u32> {
  let inner = decorator.named_child(0)?;
  let is_entity = match inner.kind() {
    "identifier" => node_text(inner, source) == "Entity",
    "call_expression" => {
      let function = inner.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => node_text(function.child_by_field_name("property")?, source),
        _ => return None,
      };
      name == "Entity"
    }
    _ => false,
  };
  if !is_entity {
    return None;
  }
  if inner.kind() == "call_expression" {
    if let Some(arg) = inner
      .child_by_field_name("arguments")
      .and_then(|args| args.named_child(0))
    {
      if string_literal_text(arg, source).is_some() {
        return Some(line_number(arg.start_position().row));
      }
      if arg.kind() == "object" {
        if let Some(value) = object_prop_value(arg, source, "name")
          .or_else(|| object_prop_value(arg, source, "schema"))
        {
          if string_literal_text(value, source).is_some() {
            return Some(line_number(value.start_position().row));
          }
        }
        return Some(line_number(arg.start_position().row));
      }
    }
  }
  Some(line_number(decorator.start_position().row))
}

fn object_prop_value<'a>(object: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    let Some(pair_key) = child.child_by_field_name("key") else {
      continue;
    };
    let key_text = node_text(pair_key, source);
    let key_text = key_text.trim_matches(|c| c == '"' || c == '\'');
    if key_text == key {
      return child.child_by_field_name("value");
    }
  }
  None
}

struct ColumnDecl {
  /// Entity property (`email`).
  field: String,
  /// Database column (`email_address`).
  column: String,
  line: u32,
}

fn columns_from_class(class: TsNode, source: &str) -> Vec<ColumnDecl> {
  let Some(body) = class.child_by_field_name("body") else {
    return Vec::new();
  };
  let mut cols = Vec::new();
  let mut pending = Vec::new();
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() == "decorator" {
      pending.push(member);
      continue;
    }
    if member.kind() != "public_field_definition" {
      pending.clear();
      continue;
    }
    let mut decorators = pending.clone();
    pending.clear();
    for j in 0..member.named_child_count() {
      let child = member.named_child(j).unwrap();
      if child.kind() == "decorator" {
        decorators.push(child);
      }
    }
    if let Some(column) = column_from_field(member, source, &decorators) {
      if cols.iter().any(|decl: &ColumnDecl| decl.column == column) {
        continue;
      }
      let Some(field) = field_name(member, source) else {
        continue;
      };
      cols.push(ColumnDecl {
        field,
        column,
        line: column_site_line(member, source, &decorators),
      });
    }
  }
  cols
}

fn column_site_line(field: TsNode, source: &str, decorators: &[TsNode]) -> u32 {
  for decorator in decorators {
    if let Some(line) = column_name_literal_line(*decorator, source) {
      return line;
    }
  }
  if let Some(name) = field.child_by_field_name("name") {
    return line_number(name.start_position().row);
  }
  line_number(field.start_position().row)
}

fn column_name_literal_line(decorator: TsNode, source: &str) -> Option<u32> {
  let inner = decorator.named_child(0)?;
  if inner.kind() != "call_expression" {
    return None;
  }
  let function = inner.child_by_field_name("function")?;
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => node_text(function.child_by_field_name("property")?, source),
    _ => return None,
  };
  if !COLUMN_DECORATORS.contains(&name.as_str()) {
    return None;
  }
  let args = inner.child_by_field_name("arguments")?;
  let first = args.named_child(0)?;
  if first.kind() != "object" {
    return None;
  }
  let value = object_prop_value(first, source, "name")?;
  string_literal_text(value, source)?;
  Some(line_number(value.start_position().row))
}

fn column_from_field(field: TsNode, source: &str, decorators: &[TsNode]) -> Option<String> {
  let mut mapped = None;
  let mut is_column = false;
  for decorator in decorators {
    if let Some((name, map)) = column_decorator_info(*decorator, source) {
      if COLUMN_DECORATORS.contains(&name.as_str()) {
        is_column = true;
        if mapped.is_none() {
          mapped = map;
        }
      }
    }
  }
  if !is_column {
    return None;
  }
  if let Some(name) = mapped {
    return Some(name);
  }
  field_name(field, source)
}

fn column_decorator_info(decorator: TsNode, source: &str) -> Option<(String, Option<String>)> {
  let inner = decorator.named_child(0)?;
  match inner.kind() {
    "identifier" => Some((node_text(inner, source), None)),
    "call_expression" => {
      let function = inner.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => node_text(function.child_by_field_name("property")?, source),
        _ => return None,
      };
      let mut mapped = None;
      if let Some(args) = inner.child_by_field_name("arguments") {
        if let Some(first) = args.named_child(0) {
          if first.kind() == "object" {
            mapped = object_prop_literal(first, source, "name");
          }
        }
      }
      Some((name, mapped))
    }
    _ => None,
  }
}

fn field_name(field: TsNode, source: &str) -> Option<String> {
  if let Some(name) = field.child_by_field_name("name") {
    let text = node_text(name, source);
    if !text.is_empty() {
      return Some(text);
    }
  }
  for i in 0..field.named_child_count() {
    let child = field.named_child(i).unwrap();
    if child.kind() == "property_identifier" {
      let text = node_text(child, source);
      if !text.is_empty() {
        return Some(text);
      }
    }
  }
  None
}

fn collect_inject_repos(
  node: TsNode,
  source: &str,
  file_path: &str,
  injects: &mut HashMap<(String, String), HashMap<String, String>>,
) {
  if node.kind() == "class_declaration" {
    if let Some(class_name) = node
      .child_by_field_name("name")
      .map(|n| node_text(n, source))
      .filter(|s| !s.is_empty())
    {
      let mut props = HashMap::new();
      collect_class_injects(node, source, &mut props);
      if !props.is_empty() {
        injects.insert((file_path.to_owned(), class_name), props);
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_inject_repos(node.named_child(i).unwrap(), source, file_path, injects);
  }
}

fn collect_class_injects(class: TsNode, source: &str, props: &mut HashMap<String, String>) {
  let Some(body) = class.child_by_field_name("body") else {
    return;
  };
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    match member.kind() {
      "method_definition" => {
        let Some(name) = member
          .child_by_field_name("name")
          .map(|n| node_text(n, source))
        else {
          continue;
        };
        if name != "constructor" {
          continue;
        }
        let Some(params) = member.child_by_field_name("parameters").or_else(|| {
          (0..member.named_child_count()).find_map(|j| {
            let child = member.named_child(j).unwrap();
            (child.kind() == "formal_parameters").then_some(child)
          })
        }) else {
          continue;
        };
        for j in 0..params.named_child_count() {
          let param = params.named_child(j).unwrap();
          if let Some((prop, entity)) = inject_from_param_or_field(param, source) {
            props.insert(prop, entity);
          }
        }
      }
      "public_field_definition" => {
        if let Some((prop, entity)) = inject_from_param_or_field(member, source) {
          props.insert(prop, entity);
        }
      }
      _ => {}
    }
  }
}

fn inject_from_param_or_field(node: TsNode, source: &str) -> Option<(String, String)> {
  let mut entity = None;
  let mut prop = None;
  if let Some(pattern) = node
    .child_by_field_name("pattern")
    .or_else(|| node.child_by_field_name("name"))
  {
    let text = node_text(pattern, source);
    if !text.is_empty() {
      prop = Some(text);
    }
  }
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "decorator" {
      if let Some(name) = inject_repository_class(child, source) {
        entity = Some(name);
      }
    } else if prop.is_none() && matches!(child.kind(), "identifier" | "property_identifier") {
      let text = node_text(child, source);
      if !text.is_empty() {
        prop = Some(text);
      }
    }
  }
  Some((prop?, entity?))
}

fn inject_repository_class(decorator: TsNode, source: &str) -> Option<String> {
  let inner = decorator.named_child(0)?;
  if inner.kind() != "call_expression" {
    return None;
  }
  let function = inner.child_by_field_name("function")?;
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => node_text(function.child_by_field_name("property")?, source),
    _ => return None,
  };
  if name != "InjectRepository" {
    return None;
  }
  let args = inner.child_by_field_name("arguments")?;
  let first = args.named_child(0)?;
  if first.kind() != "identifier" {
    return None;
  }
  let class_name = node_text(first, source);
  if class_name.is_empty() {
    None
  } else {
    Some(class_name)
  }
}

#[allow(clippy::too_many_arguments)]
fn collect_accesses(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_to_table: &HashMap<String, String>,
  class_to_columns: &HashMap<String, ClassColumns>,
  injects: &HashMap<(String, String), HashMap<String, String>>,
  known_fn_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some(site) = repo_access(node, source, file_path, injects) {
      if let Some(table) = class_to_table.get(&site.class_name) {
        if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
          let confidence = if site.edge == "READS" {
            CONFIDENCE_READS
          } else {
            CONFIDENCE_WRITES
          };
          let at = Some((file_path, line_number(node.start_position().row)));
          push_edge(edges, &caller_id, table, site.edge, confidence, at);

          if let Some(entity) = class_to_columns.get(&site.class_name) {
            for hit in field_hits(&site, entity, source) {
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
      class_to_table,
      class_to_columns,
      injects,
      known_fn_ids,
      edges,
    );
  }
}

struct RepoAccess<'a> {
  class_name: String,
  edge: &'static str,
  method: String,
  args: Option<TsNode<'a>>,
}

fn repo_access<'a>(
  node: TsNode<'a>,
  source: &str,
  file_path: &str,
  injects: &HashMap<(String, String), HashMap<String, String>>,
) -> Option<RepoAccess<'a>> {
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
  let class_name = receiver_entity(object, source, file_path, injects)?;
  Some(RepoAccess {
    class_name,
    edge,
    method,
    args: node.child_by_field_name("arguments"),
  })
}

// ---------------------------------------------------------------------------
// Field-level arguments
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
  /// `select`: only `property: true` (or a string array) counts.
  Select,
  /// `where` / `order` / criteria.
  Where,
  /// Entity values: `save` / `insert` / `update` / `upsert`.
  Data,
}

struct FieldHit {
  column_id: String,
  edge: &'static str,
  confidence: f32,
}

/// Field-level edges for one repository call.
///
/// The gate is the entity map: a key becomes a `column:` edge only when it is a
/// `@Column`-annotated property, so relation properties, operators and dynamic
/// keys (`select: fields`, `{ [key]: 1 }`, `...dto`) emit nothing.
fn field_hits(site: &RepoAccess, entity: &ClassColumns, source: &str) -> Vec<FieldHit> {
  let mut out = Vec::new();
  let Some(args) = site.args else {
    return out;
  };
  match site.method.as_str() {
    "find" | "findOne" | "findAndCount" | "count" | "exist" | "exists" => {
      if let Some(options) = args.named_child(0) {
        if options.kind() == "object" {
          for i in 0..options.named_child_count() {
            let Some(pair) = options.named_child(i) else {
              continue;
            };
            if pair.kind() != "pair" {
              continue;
            }
            let Some(key) = pair_key(pair, source) else {
              continue;
            };
            let Some(value) = pair.child_by_field_name("value") else {
              continue;
            };
            match key.as_str() {
              "select" => walk(value, Mode::Select, entity, source, &mut out),
              "where" | "order" => walk(value, Mode::Where, entity, source, &mut out),
              _ => {}
            }
          }
        }
      }
    }
    // `findOneBy` / `findBy` / `countBy` / `existsBy`: the argument *is* the where object.
    "findBy" | "findOneBy" | "findAndCountBy" | "countBy" | "existsBy" => {
      if let Some(where_obj) = args.named_child(0) {
        walk(where_obj, Mode::Where, entity, source, &mut out);
      }
    }
    "save" | "upsert" => {
      if let Some(values) = args.named_child(0) {
        walk(values, Mode::Data, entity, source, &mut out);
      }
    }
    "insert" => {
      if let Some(values) = args.named_child(0) {
        match values.kind() {
          "object" => match object_prop_value(values, source, "values") {
            Some(inner) => walk(inner, Mode::Data, entity, source, &mut out),
            None => walk(values, Mode::Data, entity, source, &mut out),
          },
          // `insert([{…}, {…}])` — same walker, array of entity objects.
          _ => walk(values, Mode::Data, entity, source, &mut out),
        }
      }
    }
    "update" => {
      if let Some(criteria) = args.named_child(0) {
        walk(criteria, Mode::Where, entity, source, &mut out);
      }
      if let Some(values) = args.named_child(1) {
        walk(values, Mode::Data, entity, source, &mut out);
      }
    }
    "increment" | "decrement" => {
      if let Some(value) = args.named_child(1) {
        if let Some(path) = string_literal_text(value, source) {
          // A dotted path points into an embedded/relation property we cannot verify.
          if !path.contains('.') {
            push_named(&path, "WRITES", CONFIDENCE_FIELD_WRITE, entity, &mut out);
          }
        }
      }
    }
    "delete" | "remove" | "softDelete" | "restore" => {
      if let Some(criteria) = args.named_child(0) {
        if criteria.kind() == "object" {
          match object_prop_value(criteria, source, "where") {
            Some(where_obj) => walk(where_obj, Mode::Where, entity, source, &mut out),
            None => walk(criteria, Mode::Where, entity, source, &mut out),
          }
        }
      }
    }
    _ => {}
  }
  out
}

fn walk(node: TsNode, mode: Mode, entity: &ClassColumns, source: &str, out: &mut Vec<FieldHit>) {
  match node.kind() {
    "object" => {
      for i in 0..node.named_child_count() {
        let Some(child) = node.named_child(i) else {
          continue;
        };
        match child.kind() {
          "pair" => {
            let Some(key) = pair_key(child, source) else {
              continue;
            };
            let value = child.child_by_field_name("value");
            push_field(&key, value, mode, entity, source, out);
          }
          "shorthand_property_identifier" => {
            let key = node_text(child, source);
            push_field(&key, None, mode, entity, source, out);
          }
          // Spread and computed keys are unknown remainder, not evidence.
          _ => {}
        }
      }
    }
    "array" => {
      for i in 0..node.named_child_count() {
        let Some(child) = node.named_child(i) else {
          continue;
        };
        if mode == Mode::Select && child.kind() == "string" {
          if let Some(key) = string_literal_text(child, source) {
            push_named(&key, "READS", CONFIDENCE_FIELD_PROJECTION, entity, out);
          }
          continue;
        }
        walk(child, mode, entity, source, out);
      }
    }
    _ => {}
  }
}

fn push_field(
  key: &str,
  value: Option<TsNode>,
  mode: Mode,
  entity: &ClassColumns,
  source: &str,
  out: &mut Vec<FieldHit>,
) {
  if !entity.by_field.contains_key(key) {
    return;
  }
  match mode {
    Mode::Select => {
      let Some(value) = value else {
        return;
      };
      if value.kind() != "true" {
        return;
      }
    }
    Mode::Where | Mode::Data => {
      if let Some(value) = value {
        if is_undefined(value, source) {
          return;
        }
      }
    }
  }
  let (edge, confidence) = match mode {
    Mode::Select => ("READS", CONFIDENCE_FIELD_PROJECTION),
    Mode::Data => ("WRITES", CONFIDENCE_FIELD_WRITE),
    Mode::Where => ("READS", CONFIDENCE_FIELD_FILTER),
  };
  push_named(key, edge, confidence, entity, out);
}

fn push_named(
  key: &str,
  edge: &'static str,
  confidence: f32,
  entity: &ClassColumns,
  out: &mut Vec<FieldHit>,
) {
  let Some(column) = entity.by_field.get(key) else {
    return;
  };
  out.push(FieldHit {
    column_id: column_id(&entity.schema, &entity.table, column),
    edge,
    confidence,
  });
}

fn is_undefined(node: TsNode, source: &str) -> bool {
  node.kind() == "undefined"
    || (node.kind() == "identifier" && node_text(node, source) == "undefined")
}

fn receiver_entity(
  object: TsNode,
  source: &str,
  file_path: &str,
  injects: &HashMap<(String, String), HashMap<String, String>>,
) -> Option<String> {
  match object.kind() {
    "identifier" => {
      let name = node_text(object, source);
      is_class_ident(&name).then_some(name)
    }
    "call_expression" => get_repository_entity(object, source),
    "member_expression" => {
      if let Some(entity) = get_repository_entity(object, source) {
        return Some(entity);
      }
      let inner = object.child_by_field_name("object")?;
      if inner.kind() != "this" && node_text(inner, source) != "this" {
        return None;
      }
      let prop = object.child_by_field_name("property")?;
      let prop_name = node_text(prop, source);
      let class_name = enclosing_class_name(object, source)?;
      injects
        .get(&(file_path.to_owned(), class_name))
        .and_then(|m| m.get(&prop_name))
        .cloned()
    }
    _ => None,
  }
}

fn get_repository_entity(node: TsNode, source: &str) -> Option<String> {
  let call = match node.kind() {
    "call_expression" => node,
    "member_expression" => return None,
    _ => return None,
  };
  let function = call.child_by_field_name("function")?;
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => node_text(function.child_by_field_name("property")?, source),
    _ => return None,
  };
  if name != "getRepository" {
    return None;
  }
  let args = call.child_by_field_name("arguments")?;
  let first = args.named_child(0)?;
  if first.kind() != "identifier" {
    return None;
  }
  let class_name = node_text(first, source);
  is_class_ident(&class_name).then_some(class_name)
}

fn is_class_ident(name: &str) -> bool {
  name
    .chars()
    .next()
    .map(|c| c.is_ascii_uppercase())
    .unwrap_or(false)
}

fn enclosing_class_name(mut node: TsNode, source: &str) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    if node.kind() == "class_declaration" {
      return node
        .child_by_field_name("name")
        .map(|n| node_text(n, source))
        .filter(|s| !s.is_empty());
    }
  }
  None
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

fn iter_decorators(node: TsNode) -> impl Iterator<Item = TsNode> {
  (0..node.named_child_count()).filter_map(move |i| {
    let child = node.named_child(i)?;
    (child.kind() == "decorator").then_some(child)
  })
}

fn object_prop_literal(object: TsNode, source: &str, key: &str) -> Option<String> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    let Some(pair_key) = pair_key(child, source) else {
      continue;
    };
    if pair_key != key {
      continue;
    }
    let value = child.child_by_field_name("value")?;
    return string_literal_text(value, source);
  }
  None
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
          let child = node.named_child(i).unwrap();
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
        if node.named_child(i).unwrap().kind() == "template_substitution" {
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

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed_fns: &[&str]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-typeorm-extract-{}-{}",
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
    );
    let result = TypeOrmExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn entity_name_and_columns() {
    let result = extract_with_seed(
      &[(
        "src/user.entity.ts",
        "@Entity({ name: 'users' })\nexport class User {\n  @PrimaryGeneratedColumn()\n  id: number;\n  @Column()\n  email: string;\n  @OneToMany(() => Post, (p) => p.user)\n  posts: Post[];\n}\n",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.email"));
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.posts"));
  }

  #[test]
  fn entity_table_name_key() {
    let result = extract_with_seed(
      &[(
        "src/user.entity.ts",
        "@Entity({ tableName: 'users' })\nexport class User {}\n",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
  }

  #[test]
  fn entity_string_arg() {
    let result = extract_with_seed(
      &[(
        "src/user.entity.ts",
        "@Entity('users')\nexport class User {}\n",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
  }

  #[test]
  fn entity_without_name_uses_class() {
    let result = extract_with_seed(
      &[("src/user.entity.ts", "@Entity()\nexport class User {}\n")],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.User"));
  }

  #[test]
  fn schema_and_column_map() {
    let result = extract_with_seed(
      &[(
        "src/event.entity.ts",
        "@Entity({ name: 'events', schema: 'analytics' })\nexport class Event {\n  @Column({ name: 'event_name' })\n  name: string;\n}\n",
      )],
      &[],
    );
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "table:analytics.events"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:analytics.events.event_name"));
  }

  #[test]
  fn inject_repository_find_and_save() {
    let result = extract_with_seed(
      &[
        (
          "src/user.entity.ts",
          "@Entity({ name: 'users' })\nexport class User {\n  @Column()\n  email: string;\n}\n",
        ),
        (
          "src/user.service.ts",
          "export class UserService {\n  constructor(@InjectRepository(User) private users) {}\n  async list() { return this.users.find(); }\n  async create() { return this.users.save({ email: 'a' }); }\n}",
        ),
      ],
      &[
        "fn:src/user.service.ts#UserService.list",
        "fn:src/user.service.ts#UserService.create",
      ],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/user.service.ts#UserService.list"
        && e.dst == "table:public.users"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:src/user.service.ts#UserService.create"
        && e.dst == "table:public.users"
    }));
  }

  #[test]
  fn get_repository_find() {
    let result = extract_with_seed(
      &[
        (
          "src/user.entity.ts",
          "@Entity({ name: 'users' })\nexport class User {}\n",
        ),
        (
          "src/users.ts",
          "export async function listUsers() { return getRepository(User).find(); }\n",
        ),
      ],
      &["fn:src/users.ts#listUsers"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/users.ts#listUsers" && e.dst == "table:public.users"
    }));
  }

  #[test]
  fn skips_ident_entity_name() {
    let result = extract_with_seed(
      &[(
        "src/user.entity.ts",
        "@Entity({ name: dynamicName })\nexport class User {}\n",
      )],
      &[],
    );
    assert!(result.nodes.is_empty());
  }

  const ENTITY: &str = "@Entity({ name: 'users' })\nexport class User {\n  @PrimaryGeneratedColumn()\n  id: number;\n  @Column({ name: 'email_address' })\n  email: string;\n  @Column()\n  name: string;\n  @OneToMany(() => Post, (p) => p.user)\n  posts: Post[];\n}\nexport class Post {}\n";

  fn service_extract(method: &str, fn_name: &str) -> ExtractResult {
    let source = format!(
      "export class UserService {{\n  constructor(@InjectRepository(User) private users) {{}}\n  async {fn_name}() {{ {method} }}\n}}"
    );
    let seed = format!("fn:src/user.service.ts#UserService.{fn_name}");
    extract_with_seed(
      &[
        ("src/user.entity.ts", ENTITY),
        ("src/user.service.ts", &source),
      ],
      &[&seed],
    )
  }

  fn column_edges(result: &ExtractResult, src: &str, kind: &str) -> Vec<(String, f32)> {
    let mut edges: Vec<(String, f32)> = result
      .edges
      .iter()
      .filter(|e| e.src == src && e.kind == kind && e.dst.starts_with("column:"))
      .map(|e| (e.dst.clone(), e.confidence))
      .collect();
    edges.sort_by(|a, b| a.0.cmp(&b.0));
    edges
  }

  #[test]
  fn column_map_uses_property_and_mapped_name() {
    let result = service_extract(
      "return this.users.find({ select: { email: true } });",
      "emails",
    );
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.email_address"));
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "column:public.users.email"));
    assert_eq!(
      column_edges(
        &result,
        "fn:src/user.service.ts#UserService.emails",
        "READS"
      ),
      vec![("column:public.users.email_address".to_owned(), 0.85)]
    );
  }

  #[test]
  fn select_and_where_read_columns() {
    let result = service_extract(
      "return this.users.find({ select: { email: true }, where: { name: 'A' } });",
      "lookup",
    );
    assert_eq!(
      column_edges(
        &result,
        "fn:src/user.service.ts#UserService.lookup",
        "READS"
      ),
      vec![
        ("column:public.users.email_address".to_owned(), 0.85),
        ("column:public.users.name".to_owned(), 0.75),
      ]
    );
  }

  #[test]
  fn find_one_by_object_is_where() {
    let result = service_extract(
      "return this.users.findOneBy({ email: 'a@b.c' });",
      "byEmail",
    );
    assert_eq!(
      column_edges(
        &result,
        "fn:src/user.service.ts#UserService.byEmail",
        "READS"
      ),
      vec![("column:public.users.email_address".to_owned(), 0.75)]
    );
  }

  #[test]
  fn save_and_update_write_columns() {
    let save = service_extract("return this.users.save({ email, name });", "save");
    assert_eq!(
      column_edges(&save, "fn:src/user.service.ts#UserService.save", "WRITES"),
      vec![
        ("column:public.users.email_address".to_owned(), 0.85),
        ("column:public.users.name".to_owned(), 0.85),
      ]
    );

    let update = service_extract("return this.users.update({ id }, { name: n });", "rename");
    assert_eq!(
      column_edges(
        &update,
        "fn:src/user.service.ts#UserService.rename",
        "READS"
      ),
      vec![("column:public.users.id".to_owned(), 0.75)]
    );
    assert_eq!(
      column_edges(
        &update,
        "fn:src/user.service.ts#UserService.rename",
        "WRITES"
      ),
      vec![("column:public.users.name".to_owned(), 0.85)]
    );
  }

  #[test]
  fn relation_property_skipped() {
    let result = service_extract(
      "return this.users.find({ select: { posts: true }, where: { posts: { id: 1 } } });",
      "withPosts",
    );
    assert!(column_edges(
      &result,
      "fn:src/user.service.ts#UserService.withPosts",
      "READS"
    )
    .is_empty());
    assert!(result.edges.iter().any(|e| {
      e.src == "fn:src/user.service.ts#UserService.withPosts" && e.dst == "table:public.users"
    }));
  }

  #[test]
  fn insert_array_writes_columns() {
    let result = service_extract(
      "return this.users.insert([{ email }, { name }]);",
      "insertMany",
    );
    assert_eq!(
      column_edges(
        &result,
        "fn:src/user.service.ts#UserService.insertMany",
        "WRITES"
      ),
      vec![
        ("column:public.users.email_address".to_owned(), 0.85),
        ("column:public.users.name".to_owned(), 0.85),
      ]
    );
  }

  #[test]
  fn insert_values_array_writes_columns() {
    let result = service_extract(
      "return this.users.insert({ values: [{ email }] });",
      "insertValues",
    );
    assert_eq!(
      column_edges(
        &result,
        "fn:src/user.service.ts#UserService.insertValues",
        "WRITES"
      ),
      vec![("column:public.users.email_address".to_owned(), 0.85)]
    );
  }

  #[test]
  fn upsert_and_save_arrays_write_columns() {
    let upsert = service_extract(
      "return this.users.upsert([{ email }, { name }], ['id']);",
      "upsertMany",
    );
    assert_eq!(
      column_edges(
        &upsert,
        "fn:src/user.service.ts#UserService.upsertMany",
        "WRITES"
      ),
      vec![
        ("column:public.users.email_address".to_owned(), 0.85),
        ("column:public.users.name".to_owned(), 0.85),
      ]
    );

    let save = service_extract("return this.users.save([{ name }]);", "saveMany");
    assert_eq!(
      column_edges(
        &save,
        "fn:src/user.service.ts#UserService.saveMany",
        "WRITES"
      ),
      vec![("column:public.users.name".to_owned(), 0.85)]
    );
  }

  #[test]
  fn dynamic_select_emits_table_only() {
    let result = service_extract("return this.users.find({ select: fields });", "dynamic");
    assert!(column_edges(
      &result,
      "fn:src/user.service.ts#UserService.dynamic",
      "READS"
    )
    .is_empty());
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/user.service.ts#UserService.dynamic"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_READS).abs() < f32::EPSILON
    }));
  }

  #[test]
  fn table_edge_unchanged_with_column_edges() {
    let result = service_extract(
      "return this.users.find({ select: { email: true } });",
      "list",
    );
    let table = result
      .edges
      .iter()
      .find(|e| e.src == "fn:src/user.service.ts#UserService.list" && e.dst == "table:public.users")
      .expect("table READS");
    assert_eq!(table.kind, "READS");
    assert!((table.confidence - CONFIDENCE_READS).abs() < f32::EPSILON);
    assert_eq!(table.source_path.as_deref(), Some("src/user.service.ts"));
    assert_eq!(table.source_line, Some(3));
  }
}
