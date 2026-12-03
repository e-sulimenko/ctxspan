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
    let mut parsed = Vec::new();

    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }

      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      parsed.push((file_path, source, tree));
    }

    let mut unique_models: HashMap<String, Option<String>> = HashMap::new();
    for (file_path, source, tree) in &parsed {
      let mut schema_cols: HashMap<String, String> = HashMap::new();
      let mut model_cols: HashMap<String, Option<String>> = HashMap::new();
      collect_mongoose_bindings(
        tree.root_node(),
        source,
        file_path,
        &mut schema_cols,
        &mut model_cols,
        &mut unique_models,
        &mut nodes,
      );
    }

    for (file_path, source, tree) in &parsed {
      let mut schema_cols: HashMap<String, String> = HashMap::new();
      let mut model_cols: HashMap<String, Option<String>> = HashMap::new();
      collect_mongoose_bindings(
        tree.root_node(),
        source,
        file_path,
        &mut schema_cols,
        &mut model_cols,
        &mut unique_models,
        &mut nodes,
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
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn collect_mongoose_bindings(
  node: TsNode,
  source: &str,
  file_path: &str,
  schema_cols: &mut HashMap<String, String>,
  model_cols: &mut HashMap<String, Option<String>>,
  unique_models: &mut HashMap<String, Option<String>>,
  nodes: &mut Vec<Node>,
) {
  match node.kind() {
    "new_expression" => {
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
      if let Some(collection) = model_call_collection(node, source, schema_cols) {
        if let Some(model_name) = model_call_name(node, source) {
          record_unique_model(unique_models, model_name, collection.clone());
        }
        let line = model_collection_line(node, source);
        push_collection_node(nodes, &collection, file_path, line);
        if let Some(ident) = assigned_ident(node, source) {
          record_model_binding(model_cols, ident, collection);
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
      model_cols,
      unique_models,
      nodes,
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

fn model_call_collection(
  node: TsNode,
  source: &str,
  schema_cols: &HashMap<String, String>,
) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if !is_model_fn(function, source) {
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
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((collection, edge_kind)) = mongo_access(node, source, model_cols) {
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

  for i in 0..node.named_child_count() {
    collect_mongo_edges(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      model_cols,
      nodes,
      edges,
    );
  }
}

fn mongo_access(
  node: TsNode,
  source: &str,
  model_cols: &HashMap<String, Option<String>>,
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
  let collection = collection_name_from_expr(object, source, model_cols)?;
  Some((collection, edge_kind))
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
  model_cols: &HashMap<String, Option<String>>,
) -> Option<String> {
  match node.kind() {
    "call_expression" => collection_from_collection_call(node, source),
    "member_expression" => {
      let object = node.child_by_field_name("object")?;
      collection_name_from_expr(object, source, model_cols)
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
}
