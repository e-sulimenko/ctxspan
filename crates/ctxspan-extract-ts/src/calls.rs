use std::collections::{HashMap, HashSet};

use ctxspan_core::{line_number, Edge};
use tree_sitter::{Node as TsNode, Tree};

use crate::ids::fn_id;
use crate::routes::inline_route_handler;

pub const CONFIDENCE_SAME_MOD: f32 = 0.90;
pub const CONFIDENCE_IMPORT: f32 = 0.85;
pub const CONFIDENCE_THIS_FIELD: f32 = 0.80;

#[derive(Debug, Clone)]
pub struct CallIndex {
  known_fn_ids: HashSet<String>,
  imports_by_mod: HashMap<String, Vec<String>>,
  /// Class short name -> `class:` ids. The same name may exist in several files.
  class_ids_by_name: HashMap<String, Vec<String>>,
  /// `class:` id -> base `class:` ids from EXTENDS.
  bases_by_class: HashMap<String, Vec<String>>,
}

impl CallIndex {
  pub fn build(nodes: &[ctxspan_core::Node], edges: &[Edge]) -> Self {
    let known_fn_ids = nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .map(|n| n.id.clone())
      .collect();

    let mut imports_by_mod: HashMap<String, Vec<String>> = HashMap::new();
    for edge in edges.iter().filter(|e| e.kind == "IMPORTS") {
      imports_by_mod
        .entry(edge.src.clone())
        .or_default()
        .push(edge.dst.clone());
    }

    let mut class_ids_by_name: HashMap<String, Vec<String>> = HashMap::new();
    for node in nodes.iter().filter(|n| n.kind == "class") {
      if let Some(name) = class_short_name(&node.id) {
        class_ids_by_name
          .entry(name)
          .or_default()
          .push(node.id.clone());
      }
    }

    let mut bases_by_class: HashMap<String, Vec<String>> = HashMap::new();
    for edge in edges.iter().filter(|e| e.kind == "EXTENDS") {
      bases_by_class
        .entry(edge.src.clone())
        .or_default()
        .push(edge.dst.clone());
    }

    Self {
      known_fn_ids,
      imports_by_mod,
      class_ids_by_name,
      bases_by_class,
    }
  }

  /// A method defined in the same module as `factory` (unique by name). Used
  /// for `this.<field>.<method>()` where `this.<field>` came from a factory.
  fn method_in_module_of(&self, factory: &str, method: &str) -> Option<(String, f32)> {
    let rest = factory.strip_prefix("fn:")?;
    let (path, _) = rest.split_once('#')?;
    let prefix = format!("fn:{path}#");
    let mut hits: Vec<String> = self
      .known_fn_ids
      .iter()
      .filter(|id| {
        id.starts_with(&prefix) && class_method_name(id) == Some(method) && !is_test_fn_id(id)
      })
      .cloned()
      .collect();
    // The factory file usually just does `return new X(...)` with `X` imported
    // from a sibling module, so the method lives on that class.
    let factory_mod = crate::ids::mod_id_from_file_path(path);
    for imported in self.imports_by_mod.get(&factory_mod).into_iter().flatten() {
      if !imported.starts_with("class:") {
        continue;
      }
      if let Some(id) = class_method_id(imported, method) {
        if self.known_fn_ids.contains(&id) && !is_test_fn_id(&id) {
          hits.push(id);
        }
      }
    }
    hits.sort();
    hits.dedup();
    match hits.len() {
      1 => Some((hits.remove(0), CONFIDENCE_THIS_FIELD)),
      _ => None,
    }
  }

  /// `import { x } from './barrel'` where the barrel re-exports `x`
  /// (`export { x } from './impl'`). One hop only: the barrel's own IMPORTS
  /// edges are indexed by its module id.
  fn reexported_fn(&self, mod_node_id: &str, name: &str) -> Option<String> {
    let mut hits: Vec<&String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for imported in self.imports_by_mod.get(mod_node_id).into_iter().flatten() {
      if !imported.starts_with("mod:") {
        continue;
      }
      for dst in self.imports_by_mod.get(imported).into_iter().flatten() {
        if dst.starts_with("fn:") && fn_name_matches(dst, name) && seen.insert(dst.as_str()) {
          hits.push(dst);
        }
      }
    }
    match hits.len() {
      1 => Some(hits[0].clone()),
      _ => None,
    }
  }

  /// `Base.method` inherited by one of `class_ids` when exactly one ancestor
  /// defines it. `this.create()` and `service.create()` on inherited CRUD
  /// methods stay `unlinked` without this walk.
  fn inherited_method(&self, class_ids: &[String], method: &str) -> Option<(String, f32)> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack: Vec<&String> = Vec::new();
    for class_id in class_ids {
      if let Some(bases) = self.bases_by_class.get(class_id) {
        stack.extend(bases.iter());
      }
    }
    let mut hits: Vec<String> = Vec::new();
    while let Some(class_id) = stack.pop() {
      if !seen.insert(class_id.as_str()) {
        continue;
      }
      if let Some(bases) = self.bases_by_class.get(class_id) {
        stack.extend(bases.iter());
      }
      if let Some(id) = class_method_id(class_id, method) {
        if self.known_fn_ids.contains(&id) && !is_test_fn_id(&id) {
          hits.push(id);
        }
      }
    }
    hits.sort();
    hits.dedup();
    match hits.len() {
      1 => Some((hits.remove(0), CONFIDENCE_IMPORT)),
      _ => None,
    }
  }

  fn inherited_method_for_type(&self, ty: &str, method: &str) -> Option<(String, f32)> {
    let class_ids = self.class_ids_by_name.get(ty)?;
    self.inherited_method(class_ids, method)
  }
}

fn class_short_name(id: &str) -> Option<String> {
  let rest = id.strip_prefix("class:")?;
  rest.rsplit_once('#').map(|(_, name)| name.to_owned())
}

fn class_method_id(class_id: &str, method: &str) -> Option<String> {
  let rest = class_id.strip_prefix("class:")?;
  let (path, name) = rest.rsplit_once('#')?;
  Some(format!("fn:{path}#{name}.{method}"))
}

pub fn extract_calls(
  source: &str,
  tree: &Tree,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
) -> Vec<Edge> {
  let mut edges = Vec::new();
  let this_fields =
    collect_this_factory_fields(tree.root_node(), source, file_path, mod_node_id, index);
  walk_node(
    tree.root_node(),
    source,
    file_path,
    mod_node_id,
    index,
    &this_fields,
    &mut edges,
  );
  edges
}

/// `this._authServiceClient = createAuthServiceClient(...)` in a constructor.
/// Later `this._authServiceClient.getAccounts()` is a call into the client
/// module, not `unlinked`: map the field to the factory fn.
fn collect_this_factory_fields(
  root: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
) -> HashMap<String, String> {
  let empty = HashMap::new();
  let mut fields = HashMap::new();
  let mut stack = vec![root];
  while let Some(node) = stack.pop() {
    if node.kind() == "assignment_expression" {
      if let (Some(left), Some(right)) = (
        node.child_by_field_name("left"),
        node.child_by_field_name("right"),
      ) {
        if let Some(field) = this_member_field(left, source) {
          if right.kind() == "call_expression" {
            if let Some(function) = right.child_by_field_name("function") {
              if let Some((dst, _)) = resolve_call_target(
                function,
                source,
                file_path,
                mod_node_id,
                None,
                &empty,
                &empty,
                index,
              ) {
                fields.entry(field).or_insert(dst);
              }
            }
          }
        }
      }
    }
    for i in 0..node.named_child_count() {
      stack.push(node.named_child(i).unwrap());
    }
  }
  fields
}

/// `this.<field>` → field name.
fn this_member_field(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "member_expression" {
    return None;
  }
  let object = node.child_by_field_name("object")?;
  if !matches!(object.kind(), "this" | "this_expression") {
    return None;
  }
  let property = node.child_by_field_name("property")?;
  let name = node_text(property, source);
  if name.is_empty() {
    None
  } else {
    Some(name)
  }
}

fn walk_node(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
  this_fields: &HashMap<String, String>,
  edges: &mut Vec<Edge>,
) {
  if is_function_declaration(node.kind()) {
    if let (Some(name), Some(body)) = (
      function_name(node, source),
      node.child_by_field_name("body"),
    ) {
      let caller_id = fn_id(file_path, &name);
      if index.known_fn_ids.contains(&caller_id) {
        walk_function_body(
          body,
          source,
          file_path,
          mod_node_id,
          &caller_id,
          None,
          index,
          this_fields,
          edges,
        );
      }
    }
    return;
  }

  if let Some((name, body)) = local_callable(node, source) {
    let caller_id = fn_id(file_path, &name);
    if index.known_fn_ids.contains(&caller_id) {
      walk_function_body(
        body,
        source,
        file_path,
        mod_node_id,
        &caller_id,
        None,
        index,
        this_fields,
        edges,
      );
    }
    // A declarator holds one callable; nested arrow functions are visited as its body.
    return;
  }

  if let Some((name, body)) = object_resolver_callable(node, source) {
    let caller_id = fn_id(file_path, &name);
    if index.known_fn_ids.contains(&caller_id) {
      walk_function_body(
        body,
        source,
        file_path,
        mod_node_id,
        &caller_id,
        None,
        index,
        this_fields,
        edges,
      );
    }
    return;
  }

  if node.kind() == "class_declaration" {
    if let Some(body) = node.child_by_field_name("body") {
      walk_class_methods(
        body,
        source,
        file_path,
        mod_node_id,
        index,
        this_fields,
        edges,
      );
    }
    return;
  }

  if let Some(handler) = inline_route_handler(node, source) {
    let caller_id = fn_id(file_path, &handler.name);
    if index.known_fn_ids.contains(&caller_id) {
      walk_function_body(
        handler.body,
        source,
        file_path,
        mod_node_id,
        &caller_id,
        None,
        index,
        this_fields,
        edges,
      );
    }
    return;
  }

  for i in 0..node.named_child_count() {
    walk_node(
      node.named_child(i).unwrap(),
      source,
      file_path,
      mod_node_id,
      index,
      this_fields,
      edges,
    );
  }
}

/// `const handler = async () => {}` and `exports.handler = function () {}`.
fn local_callable<'a>(node: TsNode<'a>, source: &str) -> Option<(String, TsNode<'a>)> {
  match node.kind() {
    "variable_declarator" => {
      let name = node.child_by_field_name("name")?;
      if name.kind() != "identifier" {
        return None;
      }
      let value = node.child_by_field_name("value")?;
      if !is_function_like(value.kind()) {
        return None;
      }
      let body = value.child_by_field_name("body")?;
      Some((node_text(name, source), body))
    }
    "assignment_expression" => {
      let left = node.child_by_field_name("left")?;
      let name = cjs_export_name(left, source)
        .or_else(|| is_module_exports(left, source).then(|| "default".to_owned()))?;
      let right = node.child_by_field_name("right")?;
      if !is_function_like(right.kind()) {
        return None;
      }
      let body = right.child_by_field_name("body")?;
      Some((name, body))
    }
    _ => None,
  }
}

/// Object-literal resolvers used by graphql-js schemas:
/// `field: { resolve() {} }`, `field: { resolve: () => {} }`, `field: () => {}`.
fn object_resolver_callable<'a>(node: TsNode<'a>, source: &str) -> Option<(String, TsNode<'a>)> {
  match node.kind() {
    "method_definition" => {
      if node.parent()?.kind() != "object" {
        return None;
      }
      let method = field_name(node, source, "name")?;
      if method != "resolve" {
        return None;
      }
      let field = enclosing_object_owner(node, source)?;
      let body = node.child_by_field_name("body")?;
      Some((format!("{field}.resolve"), body))
    }
    "pair" => {
      let key = field_name(node, source, "key")?;
      let value = node.child_by_field_name("value")?;
      if !is_function_like(value.kind()) {
        return None;
      }
      if node.parent()?.kind() != "object" {
        return None;
      }
      let body = value.child_by_field_name("body")?;
      if key == "resolve" {
        let field = enclosing_object_owner(node, source)?;
        Some((format!("{field}.resolve"), body))
      } else if is_field_map_object(node.parent()?, source) {
        Some((key, body))
      } else {
        None
      }
    }
    _ => None,
  }
}

/// The object that holds GraphQL field definitions: `module.exports = {…}`,
/// `export default {…}`, or `fields: () => ({…})`. Other objects (for example
/// the `GraphQLObjectType({ name, fields })` config) must not treat their
/// properties as functions.
fn is_field_map_object(object: TsNode, source: &str) -> bool {
  let mut node = object;
  while let Some(parent) = node.parent() {
    match parent.kind() {
      "parenthesized_expression" => node = parent,
      "assignment_expression" => {
        let Some(left) = parent.child_by_field_name("left") else {
          return false;
        };
        return cjs_export_name(left, source).is_some()
          || (left.kind() == "member_expression"
            && left
              .child_by_field_name("object")
              .is_some_and(|o| node_text(o, source) == "module"));
      }
      "export_statement" => return true,
      "pair" => return field_name(parent, source, "key").as_deref() == Some("fields"),
      "arrow_function" | "function" | "function_expression" => {
        let Some(grandparent) = parent.parent() else {
          return false;
        };
        return grandparent.kind() == "pair"
          && field_name(grandparent, source, "key").as_deref() == Some("fields");
      }
      _ => return false,
    }
  }
  false
}

/// Owner of the object that contains `node`: a field key, a local `const`, or
/// an `exports.name` assignment.
fn enclosing_object_owner(node: TsNode, source: &str) -> Option<String> {
  let object = node.parent()?;
  if object.kind() != "object" {
    return None;
  }
  let owner = object.parent()?;
  match owner.kind() {
    "pair" => field_name(owner, source, "key"),
    "variable_declarator" => {
      let name = owner.child_by_field_name("name")?;
      (name.kind() == "identifier").then(|| node_text(name, source))
    }
    "assignment_expression" => {
      let left = owner.child_by_field_name("left")?;
      if left.kind() == "identifier" {
        return Some(node_text(left, source));
      }
      cjs_export_name(left, source)
    }
    _ => None,
  }
}

/// Local `const service = new FrontendDumpService()` bindings in one function body.
fn collect_local_types(node: TsNode, source: &str) -> HashMap<String, String> {
  let mut out = HashMap::new();
  collect_local_types_walk(node, source, &mut out);
  out
}

fn collect_local_types_walk(node: TsNode, source: &str, out: &mut HashMap<String, String>) {
  if is_function_like(node.kind()) {
    return;
  }
  if node.kind() == "variable_declarator" {
    if let (Some(name), Some(value)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("value"),
    ) {
      if name.kind() == "identifier" && value.kind() == "new_expression" {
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
            out.insert(node_text(name, source), ty);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_local_types_walk(node.named_child(i).unwrap(), source, out);
  }
}

fn is_function_like(kind: &str) -> bool {
  matches!(
    kind,
    "arrow_function"
      | "function"
      | "function_expression"
      | "generator_function"
      | "function_declaration"
      | "generator_function_declaration"
  )
}

fn is_module_exports(node: TsNode, source: &str) -> bool {
  if node.kind() != "member_expression" {
    return false;
  }
  let Some(object) = node.child_by_field_name("object") else {
    return false;
  };
  let Some(property) = node.child_by_field_name("property") else {
    return false;
  };
  object.kind() == "identifier"
    && node_text(object, source) == "module"
    && node_text(property, source) == "exports"
}

fn cjs_export_name(left: TsNode, source: &str) -> Option<String> {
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

fn walk_class_methods(
  body: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
  this_fields: &HashMap<String, String>,
  edges: &mut Vec<Edge>,
) {
  let class_name = body
    .parent()
    .and_then(|p| p.child_by_field_name("name"))
    .map(|n| node_text(n, source));

  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() != "method_definition" {
      continue;
    }
    let method_name = field_name(member, source, "name");
    let class_name = class_name.as_deref();
    let Some(method_name) = method_name else {
      continue;
    };
    if method_name == "constructor" {
      continue;
    }
    let caller_id = if let Some(class_name) = class_name {
      fn_id(file_path, &format!("{class_name}.{method_name}"))
    } else {
      fn_id(file_path, &method_name)
    };
    if !index.known_fn_ids.contains(&caller_id) {
      continue;
    }
    if let Some(body) = member.child_by_field_name("body") {
      walk_function_body(
        body,
        source,
        file_path,
        mod_node_id,
        &caller_id,
        class_name,
        index,
        this_fields,
        edges,
      );
    }
  }
}

fn walk_function_body(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  caller_id: &str,
  class_name: Option<&str>,
  index: &CallIndex,
  this_fields: &HashMap<String, String>,
  edges: &mut Vec<Edge>,
) {
  let local_types = collect_local_types(node, source);
  walk_function_body_with_types(
    node,
    source,
    file_path,
    mod_node_id,
    caller_id,
    class_name,
    index,
    this_fields,
    &local_types,
    edges,
  );
}

fn walk_function_body_with_types(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  caller_id: &str,
  class_name: Option<&str>,
  index: &CallIndex,
  this_fields: &HashMap<String, String>,
  local_types: &HashMap<String, String>,
  edges: &mut Vec<Edge>,
) {
  if is_function_declaration(node.kind()) {
    return;
  }

  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if let Some((dst, confidence)) = resolve_call_target(
        function,
        source,
        file_path,
        mod_node_id,
        class_name,
        this_fields,
        local_types,
        index,
      ) {
        push_call(
          edges,
          caller_id,
          &dst,
          confidence,
          file_path,
          line_number(node.start_position().row),
        );
      }
    }
  }

  for i in 0..node.named_child_count() {
    walk_function_body_with_types(
      node.named_child(i).unwrap(),
      source,
      file_path,
      mod_node_id,
      caller_id,
      class_name,
      index,
      this_fields,
      local_types,
      edges,
    );
  }
}

fn resolve_call_target(
  node: TsNode,
  source: &str,
  file_path: &str,
  mod_node_id: &str,
  class_name: Option<&str>,
  this_fields: &HashMap<String, String>,
  local_types: &HashMap<String, String>,
  index: &CallIndex,
) -> Option<(String, f32)> {
  match node.kind() {
    "identifier" => resolve_simple_name(&node_text(node, source), file_path, mod_node_id, index),
    "member_expression" | "optional_chain" => resolve_method_call(
      node,
      source,
      file_path,
      class_name,
      this_fields,
      local_types,
      index,
    ),
    _ => None,
  }
}

fn resolve_method_call(
  node: TsNode,
  source: &str,
  file_path: &str,
  class_name: Option<&str>,
  this_fields: &HashMap<String, String>,
  local_types: &HashMap<String, String>,
  index: &CallIndex,
) -> Option<(String, f32)> {
  let method = member_property_name(node, source)?;
  let object = node.child_by_field_name("object");
  if let Some(object) = object {
    match object.kind() {
      "this" | "this_expression" => {
        let class_name = class_name?;
        let id = fn_id(file_path, &format!("{class_name}.{method}"));
        if index.known_fn_ids.contains(&id) {
          return Some((id, CONFIDENCE_SAME_MOD));
        }
        let class_id = format!("class:{file_path}#{class_name}");
        return index.inherited_method(&[class_id], &method);
      }
      "member_expression" => {
        // `this.<field>.<method>()` where the field was assigned from a
        // factory call in the constructor.
        if let Some(field) = this_member_field(object, source) {
          if let Some(factory) = this_fields.get(&field) {
            if let Some(hit) = index.method_in_module_of(factory, &method) {
              return Some(hit);
            }
          }
        }
      }
      "new_expression" => {
        if let Some(ty) = object
          .child_by_field_name("constructor")
          .map(|n| node_text(n, source))
        {
          if let Some(hit) = unique_class_type_method(index, &ty, &method) {
            return Some(hit);
          }
        }
      }
      _ => {}
    }
  }
  if let Some(ty) = member_object_identifier(node, source) {
    if let Some(known) = local_types.get(&ty) {
      if let Some(hit) = unique_class_type_method(index, known, &method) {
        return Some(hit);
      }
    }
    if let Some(hit) = unique_class_type_method(index, &ty, &method) {
      return Some(hit);
    }
  }
  unique_class_method(index, &method)
}

fn member_property_name(node: TsNode, source: &str) -> Option<String> {
  if let Some(name) = property_name_from_field(node, source) {
    return Some(name);
  }
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "optional_chain" {
      if let Some(name) = property_name_from_field(child, source) {
        return Some(name);
      }
    }
  }
  None
}

fn property_name_from_field(node: TsNode, source: &str) -> Option<String> {
  let prop = node.child_by_field_name("property")?;
  match prop.kind() {
    "property_identifier" | "private_property_identifier" | "identifier" => {
      let name = node_text(prop, source);
      if name.is_empty() {
        None
      } else {
        Some(name)
      }
    }
    _ => None,
  }
}

fn member_object_identifier(node: TsNode, source: &str) -> Option<String> {
  let object = node.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let name = node_text(object, source);
  if name.is_empty() {
    None
  } else {
    Some(name)
  }
}

fn unique_class_type_method(index: &CallIndex, ty: &str, method: &str) -> Option<(String, f32)> {
  let qual = format!("{ty}.{method}");
  let hits: Vec<&String> = index
    .known_fn_ids
    .iter()
    .filter(|id| id.rsplit('#').next() == Some(qual.as_str()) && !is_test_fn_id(id))
    .collect();
  match hits.len() {
    1 => Some((hits[0].clone(), CONFIDENCE_IMPORT)),
    0 => index.inherited_method_for_type(ty, method),
    _ => None,
  }
}

/// Bare `obj.error()` without a type hint must not bind the only `.error` in the graph
/// (`this.logger.error` → `CommandLogger.error`). Typed `CommandLogger.error()` still resolves.
const AMBIGUOUS_METHOD_NAMES: &[&str] = &[
  "error", "warn", "log", "debug", "info", "trace", "verbose", "silly", "fatal", "assert",
];

fn unique_class_method(index: &CallIndex, method: &str) -> Option<(String, f32)> {
  if AMBIGUOUS_METHOD_NAMES.contains(&method) {
    return None;
  }
  let hits: Vec<&String> = index
    .known_fn_ids
    .iter()
    .filter(|id| class_method_name(id) == Some(method) && !is_test_fn_id(id))
    .collect();
  match hits.len() {
    1 => Some((hits[0].clone(), CONFIDENCE_IMPORT)),
    _ => None,
  }
}

/// Test/spec targets must not win a unique-name `CALLS` fallback. A test helper
/// named `FakeModel.find` must not capture production `OperationLaunchModel.find`.
fn is_test_fn_id(id: &str) -> bool {
  let path = id
    .strip_prefix("fn:")
    .unwrap_or(id)
    .split('#')
    .next()
    .unwrap_or("");
  let lower = path.to_ascii_lowercase();
  lower.starts_with("tests/")
    || lower.contains("/tests/")
    || lower.contains("/__tests__/")
    || lower.contains("/__mocks__/")
    || lower.contains(".spec.")
    || lower.contains(".test.")
}

fn class_method_name(fn_id: &str) -> Option<&str> {
  let after_hash = fn_id.rsplit('#').next()?;
  after_hash.rsplit_once('.').map(|(_, method)| method)
}

fn resolve_simple_name(
  name: &str,
  file_path: &str,
  mod_node_id: &str,
  index: &CallIndex,
) -> Option<(String, f32)> {
  let same_mod = fn_id(file_path, name);
  if index.known_fn_ids.contains(&same_mod) {
    return Some((same_mod, CONFIDENCE_SAME_MOD));
  }

  let imported = index
    .imports_by_mod
    .get(mod_node_id)
    .into_iter()
    .flatten()
    .filter(|id| id.starts_with("fn:") && fn_name_matches(id, name))
    .cloned()
    .collect::<Vec<_>>();

  match imported.len() {
    1 => Some((imported[0].clone(), CONFIDENCE_IMPORT)),
    0 => index
      .reexported_fn(mod_node_id, name)
      .map(|id| (id, CONFIDENCE_IMPORT)),
    _ => None,
  }
}

fn fn_name_matches(fn_id: &str, name: &str) -> bool {
  fn_id.rsplit('#').next() == Some(name)
}

fn is_function_declaration(kind: &str) -> bool {
  matches!(
    kind,
    "function_declaration" | "generator_function_declaration" | "function"
  )
}

fn function_name(node: TsNode, source: &str) -> Option<String> {
  if let Some(name) = field_name(node, source, "name") {
    return Some(name);
  }
  if node.kind() == "function" {
    if let Some(decl) = node.child_by_field_name("declarator") {
      return field_name(decl, source, "name");
    }
  }
  None
}

fn push_call(
  edges: &mut Vec<Edge>,
  src: &str,
  dst: &str,
  confidence: f32,
  file_path: &str,
  line: u32,
) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == "CALLS")
  {
    return;
  }
  edges.push(Edge::new(src, dst, "CALLS", confidence).observed(file_path, line));
}

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}
