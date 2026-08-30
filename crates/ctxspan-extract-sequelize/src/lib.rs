mod ids;
mod parse;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{table_id, table_name};
use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE_READS: f32 = 0.80;
pub const CONFIDENCE_WRITES: f32 = 0.85;

const READ_METHODS: &[&str] = &[
  "findAll",
  "findOne",
  "findByPk",
  "findAndCountAll",
  "count",
  "findOrCreate",
];
const WRITE_METHODS: &[&str] = &[
  "create",
  "update",
  "destroy",
  "bulkCreate",
  "upsert",
  "save",
  "bulkUpdate",
  "bulkDestroy",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct SequelizeExtractor;

impl Extractor for SequelizeExtractor {
  fn name(&self) -> &str {
    "sequelize"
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

    let mut class_to_table: HashMap<String, String> = HashMap::new();
    let mut nodes = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_tables(
        tree.root_node(),
        source,
        file_path,
        &mut class_to_table,
        &mut nodes,
      );
    }

    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_accesses(
        tree.root_node(),
        source,
        file_path,
        &class_to_table,
        &known_fn_ids,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn collect_tables(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_to_table: &mut HashMap<String, String>,
  nodes: &mut Vec<Node>,
) {
  if node.kind() == "class_declaration" {
    if let Some((class_name, literal)) = table_from_class(node, source) {
      register_table(class_name, &literal, file_path, class_to_table, nodes);
    }
  }
  if node.kind() == "call_expression" {
    if let Some((class_name, literal)) = table_from_define_or_init(node, source) {
      register_table(class_name, &literal, file_path, class_to_table, nodes);
    }
  }
  for i in 0..node.named_child_count() {
    collect_tables(
      node.named_child(i).unwrap(),
      source,
      file_path,
      class_to_table,
      nodes,
    );
  }
}

fn register_table(
  class_name: String,
  literal: &str,
  file_path: &str,
  class_to_table: &mut HashMap<String, String>,
  nodes: &mut Vec<Node>,
) {
  if literal.is_empty() {
    return;
  }
  let id = table_id(literal);
  let name = table_name(literal);
  if name.is_empty() {
    return;
  }
  class_to_table.insert(class_name, id.clone());
  push_table_node(nodes, &id, &name, file_path);
}

fn table_from_class(class: TsNode, source: &str) -> Option<(String, String)> {
  let class_name = class
    .child_by_field_name("name")
    .map(|n| node_text(n, source))?;
  if let Some(literal) = table_name_from_decorators(class, source) {
    return Some((class_name, literal));
  }
  let parent = class.parent()?;
  if parent.kind() == "export_statement" {
    if let Some(literal) = table_name_from_decorators(parent, source) {
      return Some((class_name, literal));
    }
  }
  None
}

fn table_name_from_decorators(node: TsNode, source: &str) -> Option<String> {
  for decorator in iter_decorators(node) {
    if let Some(literal) = table_name_from_decorator(decorator, source) {
      return Some(literal);
    }
  }
  None
}

fn iter_decorators(node: TsNode) -> impl Iterator<Item = TsNode> {
  (0..node.named_child_count()).filter_map(move |i| {
    let child = node.named_child(i)?;
    if child.kind() == "decorator" {
      Some(child)
    } else {
      None
    }
  })
}

fn table_name_from_decorator(decorator: TsNode, source: &str) -> Option<String> {
  let inner = decorator.named_child(0)?;
  match inner.kind() {
    "identifier" => None,
    "call_expression" => {
      let function = inner.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => node_text(function.child_by_field_name("property")?, source),
        _ => return None,
      };
      if name != "Table" {
        return None;
      }
      let args = inner.child_by_field_name("arguments")?;
      table_name_from_args(args, source)
    }
    _ => None,
  }
}

fn table_name_from_args(args: TsNode, source: &str) -> Option<String> {
  let first = args.named_child(0)?;
  if let Some(text) = string_literal_text(first, source) {
    return Some(text);
  }
  if first.kind() == "object" {
    return object_prop_literal(first, source, "tableName");
  }
  None
}

fn table_from_define_or_init(call: TsNode, source: &str) -> Option<(String, String)> {
  let function = call.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let method = function
    .child_by_field_name("property")
    .map(|n| node_text(n, source))?;
  let args = call.child_by_field_name("arguments")?;
  match method.as_str() {
    "define" => {
      let model_name = args
        .named_child(0)
        .and_then(|n| string_literal_text(n, source))?;
      let literal = object_arg_prop(args, source, "tableName")?;
      Some((model_name, literal))
    }
    "init" => {
      let object = function.child_by_field_name("object")?;
      if object.kind() != "identifier" {
        return None;
      }
      let class_name = node_text(object, source);
      if !is_class_ident(&class_name) {
        return None;
      }
      let literal = object_arg_prop(args, source, "tableName")?;
      Some((class_name, literal))
    }
    _ => None,
  }
}

fn object_arg_prop(args: TsNode, source: &str, key: &str) -> Option<String> {
  for i in 0..args.named_child_count() {
    let arg = args.named_child(i).unwrap();
    if arg.kind() == "object" {
      if let Some(value) = object_prop_literal(arg, source, key) {
        return Some(value);
      }
    }
  }
  None
}

fn is_class_ident(name: &str) -> bool {
  name
    .chars()
    .next()
    .map(|c| c.is_ascii_uppercase())
    .unwrap_or(false)
}

fn collect_accesses(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_to_table: &HashMap<String, String>,
  known_fn_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((class_name, edge_kind)) = model_access(node, source) {
      if let Some(table) = class_to_table.get(&class_name).or_else(|| {
        class_to_table.get(&format!("{class_name}Entity"))
      }) {
        if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
          push_edge(edges, &caller_id, table, edge_kind);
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
      known_fn_ids,
      edges,
    );
  }
}

fn model_access(node: TsNode, source: &str) -> Option<(String, &'static str)> {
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
  } else {
    return None;
  };
  let object = function.child_by_field_name("object")?;
  let class_name = receiver_class_name(object, source)?;
  Some((class_name, edge_kind))
}

fn receiver_class_name(object: TsNode, source: &str) -> Option<String> {
  match object.kind() {
    "identifier" => {
      let name = node_text(object, source);
      if is_class_ident(&name) {
        Some(name)
      } else {
        None
      }
    }
    "member_expression" => {
      let inner = object.child_by_field_name("object")?;
      if inner.kind() != "this" && node_text(inner, source) != "this" {
        return None;
      }
      let prop = object.child_by_field_name("property")?;
      injected_model_class(&node_text(prop, source))
    }
    _ => None,
  }
}

fn injected_model_class(ident: &str) -> Option<String> {
  let base = ident.strip_suffix("Model").unwrap_or(ident);
  if base.is_empty() {
    return None;
  }
  let mut chars = base.chars();
  let first = chars.next()?;
  Some(format!("{}{}", first.to_ascii_uppercase(), chars.as_str()))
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
    "template_string" => static_template_text(node, source),
    _ => None,
  }
}

fn static_template_text(node: TsNode, source: &str) -> Option<String> {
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

fn push_table_node(nodes: &mut Vec<Node>, id: &str, name: &str, path: &str) {
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  nodes.push(Node {
    id: id.to_owned(),
    kind: "table".to_owned(),
    name: Some(name.to_owned()),
    path: Some(path.to_owned()),
  });
}

fn push_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, kind: &str) {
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
  edges.push(Edge::new(src, dst, kind, confidence));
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
      "ctxspan-sequelize-extract-{}-{}",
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
      })
      .collect();

    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed_nodes,
      Vec::new(),
    );
    let result = SequelizeExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn table_decorator_object() {
    let result = extract_with_seed(
      &[(
        "src/user.model.ts",
        "@Table({ tableName: 'users' })\nexport class User {}",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| {
      n.id == "table:public.users" && n.kind == "table" && n.name.as_deref() == Some("users")
    }));
  }

  #[test]
  fn table_decorator_string() {
    let result = extract_with_seed(
      &[("src/user.model.ts", "@Table('users')\nexport class User {}")],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
  }

  #[test]
  fn dotted_schema_literal() {
    let result = extract_with_seed(
      &[(
        "src/event.model.ts",
        "@Table({ tableName: 'analytics.events' })\nexport class Event {}",
      )],
      &[],
    );
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "table:analytics.events"));
    assert!(!result
      .nodes
      .iter()
      .any(|n| n.id == "table:public.analytics.events"));
  }

  #[test]
  fn define_table_name() {
    let result = extract_with_seed(
      &[(
        "src/order.model.ts",
        "export function defineOrder(sequelize) {\n  return sequelize.define('Order', {}, { tableName: 'orders' });\n}",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.orders"));
  }

  #[test]
  fn model_init_table_name() {
    let result = extract_with_seed(
      &[(
        "src/user.model.ts",
        "User.init({}, { tableName: 'users' });",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
  }

  #[test]
  fn find_all_reads_and_create_writes() {
    let result = extract_with_seed(
      &[
        (
          "src/user.model.ts",
          "@Table({ tableName: 'users' })\nexport class User {}",
        ),
        (
          "src/user.service.ts",
          "export class UserService {\n  async create() {\n    await User.create({});\n    return User.findAll();\n  }\n}",
        ),
      ],
      &["fn:src/user.service.ts#UserService.create"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "WRITES"
        && e.src == "fn:src/user.service.ts#UserService.create"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_WRITES).abs() < f32::EPSILON
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/user.service.ts#UserService.create"
        && e.dst == "table:public.users"
        && (e.confidence - CONFIDENCE_READS).abs() < f32::EPSILON
    }));
  }

  #[test]
  fn injected_this_model_find_all_reads() {
    let result = extract_with_seed(
      &[
        (
          "src/conversation.entity.ts",
          "@Table({ tableName: 'conversations' })\nexport class ConversationEntity {}",
        ),
        (
          "src/conversation.repository.ts",
          "export class ConversationRepository {\n  async list() { return this.conversationModel.findAll(); }\n}",
        ),
      ],
      &["fn:src/conversation.repository.ts#ConversationRepository.list"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS"
        && e.src == "fn:src/conversation.repository.ts#ConversationRepository.list"
        && e.dst == "table:public.conversations"
    }));
  }

  #[test]
  fn skips_table_without_name() {
    let result = extract_with_seed(
      &[("src/skip.model.ts", "@Table\nexport class SkipModel {}")],
      &[],
    );
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn does_not_pluralize_class_name() {
    let result = extract_with_seed(
      &[("src/user.model.ts", "@Table({})\nexport class User {}")],
      &[],
    );
    assert!(!result.nodes.iter().any(|n| n.id == "table:public.users"));
    assert!(!result.nodes.iter().any(|n| n.id == "table:public.User"));
  }

  #[test]
  fn skips_ident_table_name() {
    let result = extract_with_seed(
      &[(
        "src/user.model.ts",
        "@Table({ tableName: dynamicName })\nexport class User {}",
      )],
      &[],
    );
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_interpolated_table_name() {
    let result = extract_with_seed(
      &[(
        "src/user.model.ts",
        "@Table({ tableName: `users_${env}` })\nexport class User {}",
      )],
      &[],
    );
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn static_template_table_name() {
    let result = extract_with_seed(
      &[(
        "src/user.model.ts",
        "@Table({ tableName: `users` })\nexport class User {}",
      )],
      &[],
    );
    assert!(result.nodes.iter().any(|n| n.id == "table:public.users"));
  }
}
