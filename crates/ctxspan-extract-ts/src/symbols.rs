use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::{Node as TsNode, Tree};

use crate::ids::{class_id, fn_id};
use crate::routes::inline_route_handler;

pub const CONFIDENCE: f32 = 0.95;

pub struct SymbolExtract {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

pub fn extract_symbols(
  source: &str,
  tree: &Tree,
  file_path: &str,
  mod_node_id: &str,
) -> SymbolExtract {
  let mut out = SymbolExtract {
    nodes: Vec::new(),
    edges: Vec::new(),
  };
  walk_node(tree.root_node(), source, file_path, mod_node_id, &mut out);
  out
}

fn walk_node(
  node: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  match node.kind() {
    "function_declaration" | "generator_function_declaration" => {
      if let Some(name) = field_name(node, source, "name") {
        push_fn(
          out,
          file_path,
          &name,
          parent_mod_id,
          line_number(node.start_position().row),
        );
      }
    }
    "class_declaration" => {
      if let Some(name) = field_name(node, source, "name") {
        push_class(
          out,
          file_path,
          &name,
          parent_mod_id,
          line_number(node.start_position().row),
        );
        if let Some(body) = node.child_by_field_name("body") {
          walk_class_body(body, source, file_path, &name, parent_mod_id, out);
        }
      }
    }
    "export_statement" => walk_export(node, source, file_path, parent_mod_id, out),
    "lexical_declaration" | "variable_declaration" => {
      walk_variable_declarations(node, source, file_path, parent_mod_id, out);
    }
    "assignment_expression" => {
      walk_cjs_export_assignment(node, source, file_path, parent_mod_id, out);
    }
    "pair" => walk_resolver_pair(node, source, file_path, parent_mod_id, out),
    "call_expression" => {
      if let Some(handler) = inline_route_handler(node, source) {
        push_fn(out, file_path, &handler.name, parent_mod_id, handler.line);
      }
    }
    _ => {}
  }

  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if should_skip_child(node.kind(), child.kind()) {
      continue;
    }
    walk_node(child, source, file_path, parent_mod_id, out);
  }
}

fn should_skip_child(parent_kind: &str, child_kind: &str) -> bool {
  matches!(
    (parent_kind, child_kind),
    ("export_statement", _)
      | ("class_declaration", "class_body")
      | ("function_declaration", _)
      | ("generator_function_declaration", _)
  )
}

fn walk_export(
  node: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  if node.child_by_field_name("source").is_some() {
    return;
  }

  let declaration = node.child_by_field_name("declaration");
  let value = node.child_by_field_name("value");

  if let Some(decl) = declaration {
    match decl.kind() {
      "function_declaration" | "generator_function_declaration" => {
        if let Some(name) = field_name(decl, source, "name") {
          push_fn(
            out,
            file_path,
            &name,
            parent_mod_id,
            line_number(node.start_position().row),
          );
        }
      }
      "class_declaration" => {
        if let Some(name) = field_name(decl, source, "name") {
          push_class(
            out,
            file_path,
            &name,
            parent_mod_id,
            line_number(node.start_position().row),
          );
          if let Some(body) = decl.child_by_field_name("body") {
            walk_class_body(body, source, file_path, &name, parent_mod_id, out);
          }
        }
      }
      "lexical_declaration" | "variable_declaration" => {
        walk_variable_declarations(decl, source, file_path, parent_mod_id, out);
      }
      _ => walk_node(decl, source, file_path, parent_mod_id, out),
    }
    return;
  }

  if let Some(val) = value {
    if is_default_export(node) {
      if is_function_like(val) {
        push_fn(
          out,
          file_path,
          "default",
          parent_mod_id,
          line_number(val.start_position().row),
        );
      } else if val.kind() == "object" {
        walk_exported_fields(val, source, file_path, parent_mod_id, out);
      }
      return;
    }
    walk_node(val, source, file_path, parent_mod_id, out);
  }
}

fn is_default_export(node: TsNode) -> bool {
  for i in 0..node.child_count() {
    let child = node.child(i).unwrap();
    if child.kind() == "default" {
      return true;
    }
  }
  false
}

fn walk_class_body(
  body: TsNode,
  source: &str,
  file_path: &str,
  class_name: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() == "method_definition" {
      if let Some(name) = field_name(member, source, "name") {
        if name == "constructor" {
          continue;
        }
        let method_name = format!("{class_name}.{name}");
        push_fn(
          out,
          file_path,
          &method_name,
          parent_mod_id,
          line_number(member.start_position().row),
        );
      }
    }
  }
}

fn walk_cjs_export_assignment(
  node: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  let Some(left) = node.child_by_field_name("left") else {
    return;
  };
  let Some(right) = node.child_by_field_name("right") else {
    return;
  };
  if right.kind() == "object" && is_module_exports(left, source) {
    walk_exported_fields(right, source, file_path, parent_mod_id, out);
    return;
  }
  if !is_function_like(right) {
    return;
  }
  // `module.exports = () => {}` is the CommonJS form of an anonymous default
  // export. Without a synthetic node the whole file is invisible to `callers`
  // and `impact` (real middleware files use exactly this shape).
  let name = cjs_export_name(left, source)
    .or_else(|| is_module_exports(left, source).then(|| "default".to_owned()));
  if let Some(name) = name {
    push_fn(
      out,
      file_path,
      &name,
      parent_mod_id,
      line_number(node.start_position().row),
    );
  }
}

/// Field maps such as `module.exports = { field: { resolve() {} } }` and
/// `module.exports = { field: () => {} }`. The graphql extractor resolves these
/// to `gql:Query.field`; creating the `fn` nodes here lets CALLS run before it.
fn walk_exported_fields(
  object: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    // `module.exports = { async getConfig(req, res) {} }`: a shorthand method,
    // not a `key: value` pair. Express controllers are written this way, and
    // without the `fn` node the route extractor cannot attach `HANDLES`.
    if child.kind() == "method_definition" {
      if let Some(key) = field_name(child, source, "name") {
        push_fn(
          out,
          file_path,
          &key,
          parent_mod_id,
          line_number(child.start_position().row),
        );
      }
      continue;
    }
    // tree-sitter-typescript wraps the first `async method() {}` member of an
    // object literal in an `ERROR` node; the method is still there, just one
    // level down (real Express controllers are exactly this shape).
    if child.kind() == "ERROR" {
      for j in 0..child.named_child_count() {
        let inner = child.named_child(j).unwrap();
        if inner.kind() != "method_definition" {
          continue;
        }
        if let Some(key) = field_name(inner, source, "name") {
          push_fn(
            out,
            file_path,
            &key,
            parent_mod_id,
            line_number(inner.start_position().row),
          );
        }
      }
      continue;
    }
    if child.kind() != "pair" {
      continue;
    }
    let Some(key) = field_name(child, source, "key") else {
      continue;
    };
    let Some(value) = child.child_by_field_name("value") else {
      continue;
    };
    let line = line_number(child.start_position().row);
    if is_function_like(value) {
      push_fn(out, file_path, &key, parent_mod_id, line);
      continue;
    }
    if value.kind() != "object" {
      continue;
    }
    let Some(resolve) = resolve_property(value, source) else {
      continue;
    };
    let resolve_line = line_number(resolve.start_position().row);
    push_fn(
      out,
      file_path,
      &format!("{key}.resolve"),
      parent_mod_id,
      resolve_line,
    );
  }
}

fn resolve_property<'a>(object: TsNode<'a>, source: &str) -> Option<TsNode<'a>> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    match child.kind() {
      "method_definition" => {
        if field_name(child, source, "name").as_deref() == Some("resolve") {
          return Some(child);
        }
      }
      "pair" => {
        if field_name(child, source, "key").as_deref() == Some("resolve") {
          let value = child.child_by_field_name("value")?;
          if is_function_like(value) {
            return Some(value);
          }
          return None;
        }
      }
      _ => {}
    }
  }
  None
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

/// `const/export const obj = { async method() {} }` → `fn:<file>#obj.method`.
/// The first `async method() {}` member may sit inside a tree-sitter `ERROR`
/// node, so both shapes are handled.
fn push_object_methods(
  object_name: &str,
  object: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  for i in 0..object.named_child_count() {
    let member = object.named_child(i).unwrap();
    let mut methods: Vec<TsNode> = Vec::new();
    if member.kind() == "method_definition" {
      methods.push(member);
    } else if member.kind() == "ERROR" {
      for j in 0..member.named_child_count() {
        let inner = member.named_child(j).unwrap();
        if inner.kind() == "method_definition" {
          methods.push(inner);
        }
      }
    }
    for method in methods {
      if let Some(name) = field_name(method, source, "name") {
        push_fn(
          out,
          file_path,
          &format!("{object_name}.{name}"),
          parent_mod_id,
          line_number(method.start_position().row),
        );
      }
    }
  }
}

fn walk_variable_declarations(
  node: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  // Only an exported/module-level object is a controller-style container whose
  // methods another module imports by name. A local object literal is not.
  let module_scope = node
    .parent()
    .map(|parent| matches!(parent.kind(), "program" | "export_statement"))
    .unwrap_or(false);
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() != "variable_declarator" {
      continue;
    }
    let name_node = child.child_by_field_name("name");
    let value_node = child.child_by_field_name("value");
    let Some(name_node) = name_node else {
      continue;
    };
    if name_node.kind() != "identifier" {
      continue;
    }
    let name = node_text(name_node, source);
    if let Some(value) = value_node {
      if is_function_like(value) {
        push_fn(
          out,
          file_path,
          &name,
          parent_mod_id,
          line_number(child.start_position().row),
        );
      } else if value.kind() == "object" {
        // `export const systemSettingsController = { async getSystemSettings() {} }`
        // is imported by an Express route as `systemSettingsController.method`;
        // the qualified `fn` id is what the route extractor looks up.
        if module_scope {
          push_object_methods(&name, value, source, file_path, parent_mod_id, out);
        }
        // `const accessRequestCreate = { resolve() {} }` exported by shorthand
        // from `module.exports = { accessRequestCreate }`.
        if let Some(resolve) = resolve_property(value, source) {
          push_fn(
            out,
            file_path,
            &format!("{name}.resolve"),
            parent_mod_id,
            line_number(resolve.start_position().row),
          );
        }
      }
    }
  }
}

/// `field: { resolve() {} }` nested inside a schema object. Top-level
/// `module.exports` fields are handled by `walk_exported_fields`; this catches
/// fields nested in `new GraphQLObjectType({ fields: () => ({ ... }) })`.
fn walk_resolver_pair(
  node: TsNode,
  source: &str,
  file_path: &str,
  parent_mod_id: &str,
  out: &mut SymbolExtract,
) {
  let Some(key) = field_name(node, source, "key") else {
    return;
  };
  let Some(value) = node.child_by_field_name("value") else {
    return;
  };
  if value.kind() != "object" {
    return;
  }
  let Some(resolve) = resolve_property(value, source) else {
    return;
  };
  push_fn(
    out,
    file_path,
    &format!("{key}.resolve"),
    parent_mod_id,
    line_number(resolve.start_position().row),
  );
}

fn is_function_like(node: TsNode) -> bool {
  matches!(
    node.kind(),
    "arrow_function"
      | "function"
      | "function_expression"
      | "generator_function"
      | "function_declaration"
      | "generator_function_declaration"
  )
}

fn push_fn(out: &mut SymbolExtract, file_path: &str, name: &str, parent_mod_id: &str, line: u32) {
  let id = fn_id(file_path, name);
  if out.nodes.iter().any(|n| n.id == id) {
    return;
  }
  out.nodes.push(Node {
    id: id.clone(),
    kind: "fn".to_owned(),
    name: Some(name.to_owned()),
    path: Some(file_path.to_owned()),
    line: Some(line),
  });
  out
    .edges
    .push(Edge::new(parent_mod_id, id, "DEFINES", CONFIDENCE));
}

fn push_class(
  out: &mut SymbolExtract,
  file_path: &str,
  name: &str,
  parent_mod_id: &str,
  line: u32,
) {
  let id = class_id(file_path, name);
  if out.nodes.iter().any(|n| n.id == id) {
    return;
  }
  out.nodes.push(Node {
    id: id.clone(),
    kind: "class".to_owned(),
    name: Some(name.to_owned()),
    path: Some(file_path.to_owned()),
    line: Some(line),
  });
  out
    .edges
    .push(Edge::new(parent_mod_id, id, "DEFINES", CONFIDENCE));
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
