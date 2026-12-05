mod ids;
mod ts_parse;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::collection_id;
use crate::ts_parse::{is_ts_file, parse_source};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;

const READ_METHODS: &[&str] = &[
  "find",
  "findOne",
  "findById",
  "aggregate",
  "countDocuments",
  "estimatedDocumentCount",
];
const WRITE_METHODS: &[&str] = &[
  "create",
  "insertOne",
  "insertMany",
  "updateOne",
  "updateMany",
  "deleteOne",
  "deleteMany",
  "replaceOne",
  "findByIdAndUpdate",
  "findOneAndUpdate",
  "findByIdAndDelete",
  "findOneAndDelete",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct MongoQueriesExtractor;

impl Extractor for MongoQueriesExtractor {
  fn name(&self) -> &str {
    "mongodb-queries"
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

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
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

    let mut unique_models: HashMap<String, Option<String>> = HashMap::new();
    for (file_path, source, tree) in &parsed {
      let mut schema_cols: HashMap<String, String> = HashMap::new();
      let mut schema_fields: HashMap<String, Vec<(String, u32)>> = HashMap::new();
      let mut model_cols: HashMap<String, Option<String>> = HashMap::new();
      collect_mongoose_bindings(
        tree.root_node(),
        source,
        file_path,
        &mut schema_cols,
        &mut schema_fields,
        &mut model_cols,
        &mut unique_models,
        &mut nodes,
        &mut edges,
      );
    }

    // `export const LaunchModel = LaunchModelModel` (model re-export) inherits
    // the collection. Repeat a few times so alias chains resolve.
    for _ in 0..3 {
      let before = unique_models.len();
      for (_, source, tree) in &parsed {
        collect_model_aliases(tree.root_node(), source, &mut unique_models);
      }
      if unique_models.len() == before {
        break;
      }
    }

    let mut class_models: HashMap<(String, String), String> = HashMap::new();
    for (file_path, source, tree) in &parsed {
      collect_class_models(
        tree.root_node(),
        source,
        file_path,
        &unique_models,
        &mut class_models,
      );
    }

    // Class short name -> collection, but only when unambiguous. Used when a
    // resolver does `const service = new XService(); service.getMany(...)`:
    // the method lives on the shared base class, the collection only on X.
    let mut class_collections: HashMap<String, String> = HashMap::new();
    let mut ambiguous_classes: HashSet<String> = HashSet::new();
    for ((_, class_name), collection) in &class_models {
      if ambiguous_classes.contains(class_name) {
        continue;
      }
      let is_conflict = class_collections
        .get(class_name)
        .is_some_and(|existing| existing != collection);
      if is_conflict {
        class_collections.remove(class_name);
        ambiguous_classes.insert(class_name.clone());
      } else {
        class_collections
          .entry(class_name.clone())
          .or_insert_with(|| collection.clone());
      }
    }
    let class_index: HashMap<String, String> = class_collections;

    for (file_path, source, tree) in &parsed {
      let mut schema_cols: HashMap<String, String> = HashMap::new();
      let mut schema_fields: HashMap<String, Vec<(String, u32)>> = HashMap::new();
      let mut model_cols: HashMap<String, Option<String>> = HashMap::new();
      collect_mongoose_bindings(
        tree.root_node(),
        source,
        file_path,
        &mut schema_cols,
        &mut schema_fields,
        &mut model_cols,
        &mut unique_models,
        &mut nodes,
        &mut edges,
      );
      for (name, col) in &unique_models {
        if let Some(collection) = col {
          model_cols
            .entry(name.clone())
            .or_insert(Some(collection.clone()));
        }
      }
      collect_mongo_edges(
        tree.root_node(),
        source,
        file_path,
        &known_fn_ids,
        &model_cols,
        &class_models,
        &class_index,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

/// Map `class X { constructor() { super('Order') } }` to `collection:Order`,
/// so `this._model.find(...)` inside X becomes READS on that collection.
fn collect_class_models(
  node: TsNode,
  source: &str,
  file_path: &str,
  unique_models: &HashMap<String, Option<String>>,
  class_models: &mut HashMap<(String, String), String>,
) {
  if node.kind() == "class_declaration" {
    if let Some(name) = node
      .child_by_field_name("name")
      .map(|n| node_text(n, source))
    {
      if let Some(body) = node.child_by_field_name("body") {
        if let Some(collection) = class_collection(body, source, unique_models) {
          class_models.insert((file_path.to_owned(), name), collection);
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_class_models(
      node.named_child(i).unwrap(),
      source,
      file_path,
      unique_models,
      class_models,
    );
  }
}

fn class_collection(
  body: TsNode,
  source: &str,
  unique_models: &HashMap<String, Option<String>>,
) -> Option<String> {
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() != "method_definition" {
      continue;
    }
    let is_constructor = member
      .child_by_field_name("name")
      .map(|n| node_text(n, source) == "constructor")
      .unwrap_or(false);
    if !is_constructor {
      continue;
    }
    let Some(inner) = member.child_by_field_name("body") else {
      continue;
    };
    if let Some(collection) = class_body_collection(inner, source, unique_models, true) {
      return Some(collection);
    }
  }
  class_body_collection(body, source, unique_models, false)
}

fn class_body_collection(
  node: TsNode,
  source: &str,
  unique_models: &HashMap<String, Option<String>>,
  allow_super: bool,
) -> Option<String> {
  if node.kind() == "class_declaration" || node.kind() == "class" {
    return None;
  }
  if allow_super && node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if node_text(function, source) == "super" {
        if let Some(args) = node.child_by_field_name("arguments") {
          if let Some(first) = args.named_child(0) {
            if let Some(collection) = model_collection_from_expr(first, source, unique_models) {
              return Some(collection);
            }
          }
        }
      }
    }
  }
  if node.kind() == "assignment_expression" {
    if let Some(left) = node.child_by_field_name("left") {
      if is_model_field(left, source) {
        if let Some(right) = node.child_by_field_name("right") {
          if let Some(collection) = model_collection_from_expr(right, source, unique_models) {
            return Some(collection);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(collection) = class_body_collection(
      node.named_child(i).unwrap(),
      source,
      unique_models,
      allow_super,
    ) {
      return Some(collection);
    }
  }
  None
}

fn is_model_field(node: TsNode, source: &str) -> bool {
  if node.kind() != "member_expression" {
    return false;
  }
  let Some(object) = node.child_by_field_name("object") else {
    return false;
  };
  let Some(property) = node.child_by_field_name("property") else {
    return false;
  };
  object.kind() == "this" && matches!(node_text(property, source).as_str(), "_model" | "model")
}

fn model_collection_from_expr(
  node: TsNode,
  source: &str,
  unique_models: &HashMap<String, Option<String>>,
) -> Option<String> {
  match node.kind() {
    "string" | "template_string" => string_like_text(node, source),
    "identifier" => {
      let name = node_text(node, source);
      resolve_model_name(&name, unique_models)
    }
    "member_expression" => {
      let property = node.child_by_field_name("property")?;
      if node_text(property, source) != "modelName" {
        return None;
      }
      let object = node.child_by_field_name("object")?;
      if object.kind() != "identifier" {
        return None;
      }
      resolve_model_name(&node_text(object, source), unique_models)
    }
    "call_expression" => model_call_collection(node, source, &HashMap::new())
      .or_else(|| model_call_name(node, source))
      .and_then(|name| resolve_model_name(&name, unique_models).or(Some(name))),
    "parenthesized_expression" => node
      .named_child(0)
      .and_then(|inner| model_collection_from_expr(inner, source, unique_models)),
    _ => None,
  }
}

fn resolve_model_name(
  name: &str,
  unique_models: &HashMap<String, Option<String>>,
) -> Option<String> {
  if let Some(Some(collection)) = unique_models.get(name) {
    return Some(collection.clone());
  }
  if let Some(stripped) = name.strip_suffix("Model") {
    if !stripped.is_empty() {
      return Some(stripped.to_owned());
    }
  }
  // `super(RolePermission.modelName)` where the model binding lives in another file.
  if name
    .chars()
    .next()
    .map(|c| c.is_uppercase())
    .unwrap_or(false)
  {
    return Some(name.to_owned());
  }
  None
}

fn collect_mongoose_bindings(
  node: TsNode,
  source: &str,
  file_path: &str,
  schema_cols: &mut HashMap<String, String>,
  schema_fields: &mut HashMap<String, Vec<(String, u32)>>,
  model_cols: &mut HashMap<String, Option<String>>,
  unique_models: &mut HashMap<String, Option<String>>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  match node.kind() {
    "new_expression" => {
      if let Some(object) = schema_fields_node(node, source) {
        if let Some(ident) = assigned_ident(node, source) {
          schema_fields.insert(ident, object_keys(object, source));
        }
      }
      if let Some(collection) = schema_collection_option(node, source) {
        let line = collection_literal_line(node, source)
          .unwrap_or_else(|| line_number(node.start_position().row));
        push_collection_node(nodes, &collection, file_path, line);
        if let Some(ident) = assigned_ident(node, source) {
          schema_cols.insert(ident, collection);
        }
      }
    }
    "call_expression" => {
      let binding = model_call_collection(node, source, schema_cols)
        .map(|collection| (model_call_name(node, source), collection))
        .or_else(|| discriminator_binding(node, source, model_cols, unique_models));
      if let Some((model_name, collection)) = binding {
        if let Some(model_name) = model_name.or_else(|| assigned_ident(node, source)) {
          record_unique_model(unique_models, model_name, collection.clone());
        }
        let line = model_collection_line(node, source);
        push_collection_node(nodes, &collection, file_path, line);
        if let Some(ident) = assigned_ident(node, source) {
          record_model_binding(model_cols, ident, collection.clone());
        }
        if let Some(args) = node.child_by_field_name("arguments") {
          if let Some(schema) = args.named_child(1) {
            for (field, line) in resolve_schema_fields(schema, source, schema_fields) {
              push_field_node(nodes, edges, &collection, &field, file_path, line);
            }
          }
        }
      }
    }
    _ => {}
  }

  for i in 0..node.named_child_count() {
    collect_mongoose_bindings(
      node.named_child(i).unwrap(),
      source,
      file_path,
      schema_cols,
      schema_fields,
      model_cols,
      unique_models,
      nodes,
      edges,
    );
  }
}

fn record_unique_model(
  unique_models: &mut HashMap<String, Option<String>>,
  name: String,
  collection: String,
) {
  match unique_models.get(&name) {
    None => {
      unique_models.insert(name, Some(collection));
    }
    Some(Some(existing)) if existing == &collection => {}
    Some(_) => {
      unique_models.insert(name, None);
    }
  }
}

fn model_call_name(node: TsNode, source: &str) -> Option<String> {
  let args = node.child_by_field_name("arguments")?;
  args
    .named_child(0)
    .and_then(|n| string_like_text(n, source))
    .filter(|s| !s.is_empty())
}

fn record_model_binding(
  model_cols: &mut HashMap<String, Option<String>>,
  ident: String,
  collection: String,
) {
  match model_cols.get(&ident) {
    None => {
      model_cols.insert(ident, Some(collection));
    }
    Some(Some(existing)) if existing == &collection => {}
    Some(_) => {
      model_cols.insert(ident, None);
    }
  }
}

fn assigned_ident(mut node: TsNode, source: &str) -> Option<String> {
  while let Some(parent) = node.parent() {
    match parent.kind() {
      "parenthesized_expression" => {
        node = parent;
      }
      "variable_declarator" => {
        let name = parent.child_by_field_name("name")?;
        if name.kind() != "identifier" {
          return None;
        }
        let ident = node_text(name, source);
        return (!ident.is_empty()).then_some(ident);
      }
      "assignment_expression" => {
        let left = parent.child_by_field_name("left")?;
        if left.kind() != "identifier" {
          return None;
        }
        let ident = node_text(left, source);
        return (!ident.is_empty()).then_some(ident);
      }
      _ => return None,
    }
  }
  None
}

fn is_schema_ctor(node: TsNode, source: &str) -> bool {
  match node.kind() {
    "identifier" => node_text(node, source) == "Schema",
    "member_expression" => node
      .child_by_field_name("property")
      .map(|n| node_text(n, source) == "Schema")
      .unwrap_or(false),
    _ => false,
  }
}

fn schema_collection_option(node: TsNode, source: &str) -> Option<String> {
  let ctor = node.child_by_field_name("constructor")?;
  if !is_schema_ctor(ctor, source) {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let options = args.named_child(1)?;
  if options.kind() != "object" {
    return None;
  }
  object_prop_literal(options, source, "collection")
}

fn is_model_fn(function: TsNode, source: &str) -> bool {
  match function.kind() {
    "identifier" => node_text(function, source) == "model",
    "member_expression" => function
      .child_by_field_name("property")
      .map(|n| node_text(n, source) == "model")
      .unwrap_or(false),
    _ => false,
  }
}

/// `createModelWithPlugins('Operation', schema)` and similar factories.
fn is_model_factory_fn(function: TsNode, source: &str) -> bool {
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => function
      .child_by_field_name("property")
      .map(|n| node_text(n, source))
      .unwrap_or_default(),
    _ => return false,
  };
  name.to_ascii_lowercase().contains("model")
}

fn model_call_collection(
  node: TsNode,
  source: &str,
  schema_cols: &HashMap<String, String>,
) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if !is_model_fn(function, source) && !is_model_factory_fn(function, source) {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let model_name = args
    .named_child(0)
    .and_then(|n| string_like_text(n, source))
    .filter(|s| !s.is_empty())?;
  let collection = args
    .named_child(1)
    .and_then(|schema| resolve_schema_collection(schema, source, schema_cols))
    .unwrap_or(model_name);
  (!collection.is_empty()).then_some(collection)
}

/// `OperationModel.discriminator('LaunchModel', schema)` inherits the base
/// model's collection. The discriminator name is often an enum member rather
/// than a string, so fall back to the assigned identifier.
fn discriminator_binding(
  node: TsNode,
  source: &str,
  model_cols: &HashMap<String, Option<String>>,
  unique_models: &HashMap<String, Option<String>>,
) -> Option<(Option<String>, String)> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  if node_text(property, source) != "discriminator" {
    return None;
  }
  let object = function.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let base = node_text(object, source);
  let collection = unique_models
    .get(&base)
    .and_then(|c| c.clone())
    .or_else(|| model_cols.get(&base).and_then(|c| c.clone()))?;
  Some((None, collection))
}

fn collect_model_aliases(
  node: TsNode,
  source: &str,
  unique_models: &mut HashMap<String, Option<String>>,
) {
  if node.kind() == "variable_declarator" {
    if let (Some(name), Some(value)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("value"),
    ) {
      if name.kind() == "identifier" && value.kind() == "identifier" {
        let target = node_text(value, source);
        if let Some(Some(collection)) = unique_models.get(&target).cloned() {
          record_unique_model(unique_models, node_text(name, source), collection);
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_model_aliases(node.named_child(i).unwrap(), source, unique_models);
  }
}

fn resolve_schema_collection(
  node: TsNode,
  source: &str,
  schema_cols: &HashMap<String, String>,
) -> Option<String> {
  match node.kind() {
    "identifier" => schema_cols.get(&node_text(node, source)).cloned(),
    "new_expression" => schema_collection_option(node, source),
    "object" => object_prop_literal(node, source, "collection"),
    "parenthesized_expression" => node
      .named_child(0)
      .and_then(|inner| resolve_schema_collection(inner, source, schema_cols)),
    _ => None,
  }
}

/// Top-level keys of a Mongoose schema definition:
/// `new Schema({ status: {…}, orderId: Schema.Types.ObjectId, … })`.
fn schema_fields_node<'a>(node: TsNode<'a>, source: &str) -> Option<TsNode<'a>> {
  if node.kind() != "new_expression" {
    return None;
  }
  let ctor = node.child_by_field_name("constructor")?;
  if !is_schema_ctor(ctor, source) {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let fields = args.named_child(0)?;
  (fields.kind() == "object").then_some(fields)
}

fn object_keys(object: TsNode, source: &str) -> Vec<(String, u32)> {
  let mut out = Vec::new();
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    match child.kind() {
      "pair" => {
        if let Some(key) = pair_key(child, source) {
          if !key.starts_with('$') {
            out.push((key, line_number(child.start_position().row)));
          }
        }
      }
      "method_definition" | "shorthand_property_identifier" => {
        let key = child
          .child_by_field_name("name")
          .map(|n| node_text(n, source))
          .unwrap_or_else(|| node_text(child, source));
        if !key.is_empty() && !key.starts_with('$') {
          out.push((key, line_number(child.start_position().row)));
        }
      }
      _ => {}
    }
  }
  out
}

fn resolve_schema_fields(
  node: TsNode,
  source: &str,
  schema_fields: &HashMap<String, Vec<(String, u32)>>,
) -> Vec<(String, u32)> {
  match node.kind() {
    "identifier" => schema_fields
      .get(&node_text(node, source))
      .cloned()
      .unwrap_or_default(),
    "new_expression" => schema_fields_node(node, source)
      .map(|object| object_keys(object, source))
      .unwrap_or_default(),
    "object" => object_keys(node, source),
    "parenthesized_expression" => node
      .named_child(0)
      .map(|inner| resolve_schema_fields(inner, source, schema_fields))
      .unwrap_or_default(),
    _ => Vec::new(),
  }
}

fn push_field_node(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  collection: &str,
  field: &str,
  file_path: &str,
  line: u32,
) -> String {
  let id = format!("mongo_field:{collection}.{field}");
  if !nodes.iter().any(|n| n.id == id) {
    nodes.push(Node {
      id: id.clone(),
      kind: "mongo_field".to_owned(),
      name: Some(format!("{collection}.{field}")),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  let collection_id = collection_id(collection);
  if !edges
    .iter()
    .any(|e| e.kind == "CONTAINS" && e.src == collection_id && e.dst == id)
  {
    edges.push(Edge::new(collection_id, id.clone(), "CONTAINS", 0.90).observed(file_path, line));
  }
  id
}

fn object_prop_literal(object: TsNode, source: &str, key: &str) -> Option<String> {
  object_prop_value(object, source, key).and_then(|value| string_like_text(value, source))
}

fn object_prop_value<'a>(object: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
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
    return child.child_by_field_name("value");
  }
  None
}

fn collection_literal_line(node: TsNode, source: &str) -> Option<u32> {
  match node.kind() {
    "new_expression" => {
      let args = node.child_by_field_name("arguments")?;
      let options = args.named_child(1)?;
      let value = object_prop_value(options, source, "collection")?;
      Some(line_number(value.start_position().row))
    }
    "object" => {
      let value = object_prop_value(node, source, "collection")?;
      Some(line_number(value.start_position().row))
    }
    "parenthesized_expression" => node
      .named_child(0)
      .and_then(|inner| collection_literal_line(inner, source)),
    _ => None,
  }
}

fn model_collection_line(node: TsNode, source: &str) -> u32 {
  if let Some(args) = node.child_by_field_name("arguments") {
    if let Some(schema) = args.named_child(1) {
      if let Some(line) = collection_literal_line(schema, source) {
        return line;
      }
    }
    if let Some(name) = args.named_child(0) {
      return line_number(name.start_position().row);
    }
  }
  line_number(node.start_position().row)
}

fn mongo_site_line(node: TsNode, source: &str) -> u32 {
  let method = node
    .child_by_field_name("function")
    .and_then(|function| function.child_by_field_name("property"))
    .map(|property| node_text(property, source))
    .unwrap_or_default();
  if method == "collection" {
    if let Some(args) = node.child_by_field_name("arguments") {
      for i in 0..args.named_child_count() {
        let arg = args.named_child(i).unwrap();
        if string_like_text(arg, source).is_some() {
          return line_number(arg.start_position().row);
        }
      }
    }
  }
  line_number(node.start_position().row)
}

fn pair_key(pair: TsNode, source: &str) -> Option<String> {
  let key = pair.child_by_field_name("key")?;
  match key.kind() {
    "property_identifier" | "shorthand_property_identifier" => Some(node_text(key, source)),
    "string" | "template_string" => string_like_text(key, source),
    _ => None,
  }
}

fn collect_mongo_edges(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  model_cols: &HashMap<String, Option<String>>,
  class_models: &HashMap<(String, String), String>,
  class_index: &HashMap<String, String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((collection, edge_kind)) =
      mongo_access(node, source, file_path, model_cols, class_models)
    {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        let collection_node_id = collection_id(&collection);
        let line = mongo_site_line(node, source);
        push_collection_node(nodes, &collection, file_path, line);
        push_edge(
          edges,
          &caller_id,
          &collection_node_id,
          edge_kind,
          file_path,
          line,
        );
        for (field, is_write) in selector_fields(node, source) {
          let field_id = push_field_node(nodes, edges, &collection, &field, file_path, line);
          push_edge(
            edges,
            &caller_id,
            &field_id,
            if is_write { "WRITES" } else { "READS" },
            file_path,
            line,
          );
        }
      }
    } else if let Some((collection, edge_kind)) = service_method_access(node, source, class_index) {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        let collection_node_id = collection_id(&collection);
        let line = mongo_site_line(node, source);
        push_collection_node(nodes, &collection, file_path, line);
        push_edge(
          edges,
          &caller_id,
          &collection_node_id,
          edge_kind,
          file_path,
          line,
        );
      }
    }
  }

  // A service method often calls an inherited CRUD method (`this.getById`,
  // `this.list`) instead of touching `this._model` directly. The base method
  // lives in another file and is shared by every service, so the collection
  // association is only known at the subclass. Attach it here, otherwise
  // `gql → resolver → service method` stops one hop short of the data.
  if node.kind() == "class_declaration" {
    if let Some(class_name) = node
      .child_by_field_name("name")
      .map(|n| node_text(n, source))
    {
      if let Some(collection) = class_models.get(&(file_path.to_owned(), class_name)) {
        collect_inherited_crud_edges(
          node,
          source,
          file_path,
          collection,
          known_fn_ids,
          nodes,
          edges,
        );
      }
    }
  }

  for i in 0..node.named_child_count() {
    collect_mongo_edges(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      model_cols,
      class_models,
      class_index,
      nodes,
      edges,
    );
  }
}

/// CRUD method names a service exposes on top of the shared base class. When a
/// resolver does `const service = new OrderService(); service.getById(id)`,
/// the collection is the one bound to `OrderService`, not the base class.
const SERVICE_READS: &[&str] = &[
  "get",
  "getOne",
  "getMany",
  "getById",
  "list",
  "count",
  "distinct",
  "aggregate",
  "getDistinctByRegex",
];
const SERVICE_WRITES: &[&str] = &[
  "create",
  "createOrReplace",
  "createOrMerge",
  "replace",
  "merge",
  "remove",
  "update",
  "updateMany",
  "deleteMany",
];

fn service_method_access(
  node: TsNode,
  source: &str,
  class_index: &HashMap<String, String>,
) -> Option<(String, &'static str)> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  let edge_kind = if SERVICE_READS.contains(&method.as_str()) {
    "READS"
  } else if SERVICE_WRITES.contains(&method.as_str()) {
    "WRITES"
  } else {
    return None;
  };
  let object = function.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let variable = node_text(object, source);
  let local_type = local_new_binding(node, source, &variable)?;
  let collection = class_index.get(&local_type)?;
  Some((collection.clone(), edge_kind))
}

/// Find `const <variable> = new Type(...)` in the enclosing function scope.
fn local_new_binding(node: TsNode, source: &str, variable: &str) -> Option<String> {
  let mut current = node;
  let scope = loop {
    if matches!(
      current.kind(),
      "arrow_function"
        | "function"
        | "function_expression"
        | "generator_function"
        | "function_declaration"
        | "method_definition"
        | "program"
    ) {
      break current;
    }
    current = current.parent()?;
  };
  let mut found = None;
  find_new_binding(scope, source, variable, &mut found);
  found
}

fn find_new_binding(node: TsNode, source: &str, variable: &str, found: &mut Option<String>) {
  if found.is_some() {
    return;
  }
  if node.kind() == "variable_declarator" {
    if let (Some(name), Some(value)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("value"),
    ) {
      if name.kind() == "identifier" && node_text(name, source) == variable {
        if value.kind() == "new_expression" {
          if let Some(ctor) = value.child_by_field_name("constructor") {
            let ty = match ctor.kind() {
              "identifier" => node_text(ctor, source),
              "member_expression" => ctor
                .child_by_field_name("property")
                .map(|n| node_text(n, source))
                .unwrap_or_default(),
              _ => String::new(),
            };
            if !ty.is_empty() {
              *found = Some(ty);
              return;
            }
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    find_new_binding(node.named_child(i).unwrap(), source, variable, found);
  }
}

/// CRUD methods a service calls through `this.` but that live on the shared
/// base class. The base class has no single collection, so `this.getById()`
/// inside `OrderService` is a read of `Order` — the collection of the class
/// whose constructor passed the model name.
const INHERITED_READS: &[&str] = &[
  "get",
  "getOne",
  "getMany",
  "getById",
  "list",
  "count",
  "distinct",
  "aggregate",
  "find",
  "findOne",
  "findById",
  "_makeQuery",
];
const INHERITED_WRITES: &[&str] = &[
  "create",
  "replace",
  "createOrReplace",
  "createOrMerge",
  "merge",
  "remove",
  "update",
  "updateMany",
  "deleteMany",
  "save",
];

fn collect_inherited_crud_edges(
  class: TsNode,
  source: &str,
  file_path: &str,
  collection: &str,
  known_fn_ids: &HashSet<String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(body) = class.child_by_field_name("body") else {
    return;
  };
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() != "method_definition" {
      continue;
    }
    let Some(method) = member
      .child_by_field_name("name")
      .map(|n| node_text(n, source))
    else {
      continue;
    };
    if method == "constructor" {
      continue;
    }
    let fn_node_id = format!("fn:{file_path}#{method}");
    let class_fn_id = {
      let class_name = class
        .child_by_field_name("name")
        .map(|n| node_text(n, source))
        .unwrap_or_default();
      format!("fn:{file_path}#{class_name}.{method}")
    };
    let Some(caller) = [class_fn_id, fn_node_id]
      .into_iter()
      .find(|id| known_fn_ids.contains(id))
    else {
      continue;
    };
    let Some(member_body) = member.child_by_field_name("body") else {
      continue;
    };
    let mut reads = false;
    let mut writes = false;
    scan_inherited_calls(member_body, source, &mut reads, &mut writes);
    if !reads && !writes {
      continue;
    }
    push_collection_node(
      nodes,
      collection,
      file_path,
      line_number(member.start_position().row),
    );
    let dst = collection_id(collection);
    let line = line_number(member.start_position().row);
    if reads {
      push_edge(edges, &caller, &dst, "READS", file_path, line);
    }
    if writes {
      push_edge(edges, &caller, &dst, "WRITES", file_path, line);
    }
  }
}

fn scan_inherited_calls(node: TsNode, source: &str, reads: &mut bool, writes: &mut bool) {
  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if function.kind() == "member_expression" {
        if let (Some(object), Some(property)) = (
          function.child_by_field_name("object"),
          function.child_by_field_name("property"),
        ) {
          if object.kind() == "this" {
            let method = node_text(property, source);
            if INHERITED_READS.contains(&method.as_str()) {
              *reads = true;
            }
            if INHERITED_WRITES.contains(&method.as_str()) {
              *writes = true;
            }
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    scan_inherited_calls(node.named_child(i).unwrap(), source, reads, writes);
  }
}

fn selector_fields(node: TsNode, source: &str) -> Vec<(String, bool)> {
  let Some(function) = node.child_by_field_name("function") else {
    return Vec::new();
  };
  let Some(method) = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))
  else {
    return Vec::new();
  };
  let Some(args) = node.child_by_field_name("arguments") else {
    return Vec::new();
  };
  let mut out: Vec<(String, bool)> = Vec::new();
  let mut push = |field: String, write: bool| {
    if field.is_empty() || field.starts_with('$') || field == "_id" && !write {
      return;
    }
    if let Some(existing) = out.iter_mut().find(|(name, _)| name == &field) {
      existing.1 |= write;
    } else {
      out.push((field, write));
    }
  };
  let object_arg = |index: usize| args.named_child(index).filter(|arg| arg.kind() == "object");
  match method.as_str() {
    "find"
    | "findOne"
    | "countDocuments"
    | "estimatedDocumentCount"
    | "deleteOne"
    | "deleteMany" => {
      if let Some(filter) = object_arg(0) {
        for (field, _) in object_keys(filter, source) {
          push(field, false);
        }
      }
    }
    "updateOne" | "updateMany" | "findOneAndUpdate" | "findByIdAndUpdate" => {
      if let Some(filter) = object_arg(0) {
        for (field, _) in object_keys(filter, source) {
          push(field, false);
        }
      }
      if let Some(update) = object_arg(1) {
        for i in 0..update.named_child_count() {
          let pair = update.named_child(i).unwrap();
          if pair.kind() != "pair" {
            continue;
          }
          let Some(operator) = pair_key(pair, source) else {
            continue;
          };
          if !operator.starts_with('$') {
            continue;
          }
          let Some(value) = pair.child_by_field_name("value") else {
            continue;
          };
          if value.kind() != "object" {
            continue;
          }
          for (field, _) in object_keys(value, source) {
            push(field, true);
          }
        }
      }
    }
    "replaceOne" => {
      if let Some(replacement) = object_arg(1) {
        for (field, _) in object_keys(replacement, source) {
          push(field, true);
        }
      }
    }
    "insertOne" | "create" => {
      if let Some(document) = object_arg(0) {
        for (field, _) in object_keys(document, source) {
          push(field, true);
        }
      }
    }
    _ => {}
  }
  out
}

fn mongo_access(
  node: TsNode,
  source: &str,
  file_path: &str,
  model_cols: &HashMap<String, Option<String>>,
  class_models: &HashMap<(String, String), String>,
) -> Option<(String, &'static str)> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;

  let edge_kind = if READ_METHODS.contains(&method.as_str()) {
    "READS"
  } else if WRITE_METHODS.contains(&method.as_str()) {
    "WRITES"
  } else if method == "collection" {
    return collection_from_collection_call(node, source).map(|name| (name, "READS"));
  } else {
    return None;
  };

  let object = function.child_by_field_name("object")?;
  let class_name = enclosing_class_name(node, source);
  let collection = collection_name_from_expr(
    object,
    source,
    file_path,
    model_cols,
    class_models,
    class_name.as_deref(),
  )?;
  Some((collection, edge_kind))
}

fn enclosing_class_name(node: TsNode, source: &str) -> Option<String> {
  let mut current = node;
  while let Some(parent) = current.parent() {
    if parent.kind() == "class_declaration" {
      return parent
        .child_by_field_name("name")
        .map(|n| node_text(n, source));
    }
    current = parent;
  }
  None
}

fn collection_from_collection_call(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  if method != "collection" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  string_literal_arg(args, source)
}

fn collection_name_from_expr(
  node: TsNode,
  source: &str,
  file_path: &str,
  model_cols: &HashMap<String, Option<String>>,
  class_models: &HashMap<(String, String), String>,
  class_name: Option<&str>,
) -> Option<String> {
  match node.kind() {
    "call_expression" => collection_from_collection_call(node, source),
    "member_expression" => {
      if is_model_field(node, source) {
        let class_name = class_name?;
        return class_models
          .get(&(file_path.to_owned(), class_name.to_owned()))
          .cloned();
      }
      let object = node.child_by_field_name("object")?;
      collection_name_from_expr(
        object,
        source,
        file_path,
        model_cols,
        class_models,
        class_name,
      )
    }
    "identifier" => {
      let ident = node_text(node, source);
      model_cols.get(&ident).and_then(|col| col.clone())
    }
    _ => None,
  }
}

fn string_literal_arg(args: TsNode, source: &str) -> Option<String> {
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if let Some(text) = string_like_text(arg, source) {
      return Some(text);
    }
  }
  None
}

fn string_like_text(node: TsNode, source: &str) -> Option<String> {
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

fn cjs_export_prop(left: TsNode, source: &str) -> Option<String> {
  if left.kind() != "member_expression" {
    return None;
  }
  let object = left.child_by_field_name("object")?;
  let property = left.child_by_field_name("property")?;
  let prop = node_text(property, source);
  if prop.is_empty() {
    return None;
  }
  match object.kind() {
    "identifier" if node_text(object, source) == "exports" => Some(prop),
    "member_expression" => {
      let inner_obj = object.child_by_field_name("object")?;
      let inner_prop = object.child_by_field_name("property")?;
      if node_text(inner_obj, source) == "module" && node_text(inner_prop, source) == "exports" {
        Some(prop)
      } else {
        None
      }
    }
    _ => None,
  }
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
        let id = format!("fn:{file_path}#{name}");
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
            let id = format!("fn:{file_path}#{class_name}.{method_name}");
            if known_fn_ids.contains(&id) {
              return Some(id);
            }
          }
        }
        let id = format!("fn:{file_path}#{method_name}");
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
        // `field: { resolve() {} }` — the resolver node is `field.resolve`.
        if let Some(key) = node
          .parent()
          .filter(|p| p.kind() == "object")
          .and_then(|object| object.parent())
          .filter(|p| p.kind() == "pair")
          .and_then(|pair| pair.child_by_field_name("key"))
          .map(|key| node_text(key, source))
        {
          let id = format!("fn:{file_path}#{key}.{method_name}");
          if known_fn_ids.contains(&id) {
            return Some(id);
          }
        }
      }
      "variable_declarator" => {
        let Some(name_node) = node.child_by_field_name("name") else {
          continue;
        };
        if name_node.kind() != "identifier" {
          continue;
        }
        let Some(value) = node.child_by_field_name("value") else {
          continue;
        };
        if !matches!(
          value.kind(),
          "arrow_function" | "function" | "function_expression" | "generator_function"
        ) {
          continue;
        }
        let name = node_text(name_node, source);
        let id = format!("fn:{file_path}#{name}");
        if known_fn_ids.contains(&id) {
          return Some(id);
        }
      }
      "assignment_expression" => {
        let Some(left) = node.child_by_field_name("left") else {
          continue;
        };
        let Some(right) = node.child_by_field_name("right") else {
          continue;
        };
        if !matches!(
          right.kind(),
          "arrow_function" | "function" | "function_expression" | "generator_function"
        ) {
          continue;
        }
        if let Some(name) = cjs_export_prop(left, source) {
          let id = format!("fn:{file_path}#{name}");
          if known_fn_ids.contains(&id) {
            return Some(id);
          }
        }
      }
      _ => {}
    }
  }
  None
}

fn push_collection_node(nodes: &mut Vec<Node>, name: &str, path: &str, line: u32) {
  let id = collection_id(name);
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  nodes.push(Node {
    id,
    kind: "collection".to_owned(),
    name: Some(name.to_owned()),
    path: Some(path.to_owned()),
    line: Some(line),
  });
}

fn push_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, kind: &str, file_path: &str, line: u32) {
  let confidence = if kind == "READS" {
    CONFIDENCE_READS
  } else {
    CONFIDENCE_WRITES
  };
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  edges.push(Edge::new(src, dst, kind, confidence).observed(file_path, line));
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
      "ctxspan-mongo-extract-{}-{}",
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
    let result = MongoQueriesExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn collection_find_one_reads() {
    let result = extract_with_seed(
      &[(
        "src/mongo.ts",
        "export function findUser(db) { return db.collection('users').findOne({}); }",
      )],
      &["fn:src/mongo.ts#findUser"],
    );
    assert!(result.nodes.iter().any(|n| n.id == "collection:users"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/mongo.ts#findUser" && e.dst == "collection:users"
    }));
  }

  #[test]
  fn insert_one_writes() {
    let result = extract_with_seed(
      &[(
        "src/mongo.ts",
        "export function saveUser(db) { return db.collection('users').insertOne({}); }",
      )],
      &["fn:src/mongo.ts#saveUser"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES" && e.src == "fn:src/mongo.ts#saveUser" && e.dst == "collection:users"
    }));
  }

  #[test]
  fn mongoose_unique_model_cross_file_find() {
    let result = extract_with_seed(
      &[
        (
          "models/User.js",
          "const mongoose = require('mongoose');\nconst User = mongoose.model('User', new mongoose.Schema({}));\nmodule.exports = User;\n",
        ),
        (
          "controllers/user.js",
          "const User = require('../models/User');\nexports.getLogin = function () { return User.findOne({}); }\n",
        ),
      ],
      &["fn:controllers/user.js#getLogin"],
    );
    assert!(result.nodes.iter().any(|n| n.id == "collection:User"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:controllers/user.js#getLogin" && e.dst == "collection:User"
    }));
  }

  #[test]
  fn mongoose_discriminator_and_model_alias_resolve_collection() {
    let result = extract_with_seed(
      &[
        (
          "models/Operation.ts",
          "import { Schema } from 'mongoose';\nimport createModelWithPlugins from './createModelWithPlugins';\nconst operationBaseSchema = new Schema({}, {collection: 'operations'});\nexport const OperationModel = createModelWithPlugins('Operation', operationBaseSchema);\nexport const OperationLaunchModelModel = OperationModel.discriminator(OperationType.LaunchModel, new Schema({}));\n",
        ),
        (
          "models/index.ts",
          "import { OperationLaunchModelModel } from './Operation';\nexport const OperationLaunchModel = OperationLaunchModelModel;\n",
        ),
        (
          "routes/export.ts",
          "import { OperationLaunchModel } from '../models';\nexport function exportStatistic() { return OperationLaunchModel.find({}); }\n",
        ),
      ],
      &["fn:routes/export.ts#exportStatistic"],
    );
    assert!(result.nodes.iter().any(|n| n.id == "collection:operations"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:routes/export.ts#exportStatistic"
        && e.dst == "collection:operations"
    }));
  }

  #[test]
  fn this_model_uses_super_literal_and_model_name() {
    let result = extract_with_seed(
      &[
        (
          "models/Role.js",
          "const mongoose = require('mongoose');\nconst Role = mongoose.model('Role', new mongoose.Schema({}));\nmodule.exports = Role;\n",
        ),
        (
          "services/role.js",
          "const Role = require('../models/Role');\nclass RoleService {\n  constructor(ctx) { super('Role', ctx); }\n  get(id) { return this._model.findOne({id}).lean().exec(); }\n  save() { return this._model.updateOne({}, {}); }\n}\nclass RoleByName {\n  constructor(ctx) { super(Role.modelName, ctx); }\n  list() { return this._model.find({}).lean().exec(); }\n}\n",
        ),
      ],
      &[
        "fn:services/role.js#RoleService.get",
        "fn:services/role.js#RoleService.save",
        "fn:services/role.js#RoleByName.list",
      ],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:services/role.js#RoleService.get"
        && e.dst == "collection:Role"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:services/role.js#RoleService.save"
        && e.dst == "collection:Role"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:services/role.js#RoleByName.list"
        && e.dst == "collection:Role"
    }));
  }

  #[test]
  fn schema_fields_and_selector_reads_writes() {
    let result = extract_with_seed(
      &[
        (
          "models/Order.js",
          "const mongoose = require('mongoose');\nconst schema = new mongoose.Schema({status: {type: String}, orderId: {type: String}});\nconst Order = mongoose.model('Order', schema);\nmodule.exports = Order;\n",
        ),
        (
          "services/order.js",
          "const Order = require('../models/Order');\nasync function approve(id) {\n  const order = await Order.findOne({status: 'review'});\n  return Order.updateOne({_id: id}, {$set: {status: 'approved'}});\n}\n",
        ),
      ],
      &["fn:services/order.js#approve"],
    );
    let fields: Vec<&str> = result
      .nodes
      .iter()
      .filter(|n| n.kind == "mongo_field")
      .map(|n| n.id.as_str())
      .collect();
    assert!(fields.contains(&"mongo_field:Order.status"), "{fields:?}");
    assert!(fields.contains(&"mongo_field:Order.orderId"), "{fields:?}");
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:services/order.js#approve"
        && e.dst == "mongo_field:Order.status"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:services/order.js#approve"
        && e.dst == "mongo_field:Order.status"
    }));
  }

  #[test]
  fn resolver_service_instance_reads_collection() {
    let result = extract_with_seed(
      &[
        (
          "models/AudienceQueryFilter.js",
          "const mongoose = require('mongoose');\nconst AudienceQueryFilter = mongoose.model('AudienceQueryFilter', new mongoose.Schema({}));\nmodule.exports = AudienceQueryFilter;\n",
        ),
        (
          "services/AudienceQueryFilterService.js",
          "const CrudService = require('./crud');\nclass AudienceQueryFilterService extends CrudService {\n  constructor(ctx) { super('AudienceQueryFilter', ctx); }\n}\nmodule.exports = AudienceQueryFilterService;\n",
        ),
        (
          "schema/audienceQuery.js",
          "const AudienceQueryFilterService = require('../../services/AudienceQueryFilterService');\nconst queries = {\n  supportedFilters: {\n    async resolve() {\n      const service = new AudienceQueryFilterService();\n      return service.getMany({});\n    }\n  }\n};\n",
        ),
      ],
      &["fn:schema/audienceQuery.js#supportedFilters.resolve"],
    );
    println!(
      "{:?}",
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:schema/audienceQuery.js#supportedFilters.resolve"
        && e.dst == "collection:AudienceQueryFilter"
    }));
  }
}
