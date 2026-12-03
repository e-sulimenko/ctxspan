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
    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_entities(
        tree.root_node(),
        source,
        file_path,
        &mut class_to_table,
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
        &injects,
        &known_fn_ids,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

fn collect_entities(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_to_table: &mut HashMap<String, String>,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "class_declaration" {
    if let Some((class_name, schema, table)) = entity_from_class(node, source) {
      let id = table_id(&schema, &table);
      class_to_table.insert(class_name, id.clone());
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
      for (col, col_line) in columns_from_class(node, source) {
        let cid = column_id(&schema, &table, &col);
        push_node(
          nodes,
          Node {
            id: cid.clone(),
            kind: "column".to_owned(),
            name: Some(col),
            path: Some(file_path.to_owned()),
            line: Some(col_line),
          },
        );
        push_edge(edges, &id, &cid, "CONTAINS", CONFIDENCE_SCHEMA, None);
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_entities(
      node.named_child(i).unwrap(),
      source,
      file_path,
      class_to_table,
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

fn columns_from_class(class: TsNode, source: &str) -> Vec<(String, u32)> {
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
    if let Some(col) = column_from_field(member, source, &decorators) {
      if !cols.iter().any(|(c, _)| c == &col) {
        cols.push((col, column_site_line(member, source, &decorators)));
      }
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

fn collect_accesses(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_to_table: &HashMap<String, String>,
  injects: &HashMap<(String, String), HashMap<String, String>>,
  known_fn_ids: &HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((class_name, edge_kind)) = repo_access(node, source, file_path, injects) {
      if let Some(table) = class_to_table.get(&class_name) {
        if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
          let confidence = if edge_kind == "READS" {
            CONFIDENCE_READS
          } else {
            CONFIDENCE_WRITES
          };
          push_edge(
            edges,
            &caller_id,
            table,
            edge_kind,
            confidence,
            Some((file_path, line_number(node.start_position().row))),
          );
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
      injects,
      known_fn_ids,
      edges,
    );
  }
}

fn repo_access(
  node: TsNode,
  source: &str,
  file_path: &str,
  injects: &HashMap<(String, String), HashMap<String, String>>,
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
  } else {
    return None;
  };
  let object = function.child_by_field_name("object")?;
  let class_name = receiver_entity(object, source, file_path, injects)?;
  Some((class_name, edge_kind))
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
}
