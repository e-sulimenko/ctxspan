use std::collections::{HashMap, HashSet};

use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::Node as TsNode;

use crate::schema::SCHEMA_CONFIDENCE;
use crate::{push_resolves, HandlerResolver};

const OP_TYPES: &[&str] = &["Query", "Mutation", "Subscription"];

#[derive(Debug, Clone)]
pub(crate) struct FieldDef {
  name: String,
  file_path: String,
  line: u32,
  resolver: Option<ResolverTarget>,
}

#[derive(Debug, Clone)]
enum ResolverTarget {
  /// A resolver we create from an object method or inline function.
  NewFn { id: String, name: String, line: u32 },
  /// A named function that the TypeScript extractor already indexed.
  Identifier { name: String, line: u32 },
}

pub(crate) struct GraphqlJsOutput {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

/// Collect exported field maps (`module.exports = { field: { resolve } }`).
pub(crate) fn collect_exported_fields(
  node: TsNode,
  source: &str,
  file_path: &str,
  locals: &HashMap<String, TsNode>,
  fields: &mut HashMap<String, Vec<FieldDef>>,
) {
  if let Some(object) = exported_object(node, source) {
    let mut parsed = parse_fields(object, source, file_path, locals);
    parsed.extend(parse_mixin_extensions(object, source, file_path, locals));
    if !parsed.is_empty() {
      fields
        .entry(file_path.to_owned())
        .or_default()
        .extend(parsed);
    }
  }
  for i in 0..node.named_child_count() {
    collect_exported_fields(
      node.named_child(i).unwrap(),
      source,
      file_path,
      locals,
      fields,
    );
  }
}

/// Local `const X = { ... }` objects and `const Y = queryMixin({...})` calls, so
/// `module.exports = { X }` can be expanded to the resolver declared inside `X`
/// and `activityLog: Y.activityLog` can resolve the mixin's `commonResolve`.
pub(crate) fn collect_local_objects<'a>(
  node: TsNode<'a>,
  source: &str,
) -> HashMap<String, TsNode<'a>> {
  let mut out = HashMap::new();
  collect_local_objects_walk(node, source, &mut out);
  out
}

fn collect_local_objects_walk<'a>(
  node: TsNode<'a>,
  source: &str,
  out: &mut HashMap<String, TsNode<'a>>,
) {
  if node.kind() == "variable_declarator" {
    if let (Some(name), Some(value)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("value"),
    ) {
      let wanted = matches!(value.kind(), "object" | "call_expression");
      if name.kind() == "identifier" && wanted {
        out.entry(node_text(name, source)).or_insert(value);
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_local_objects_walk(node.named_child(i).unwrap(), source, out);
  }
}

/// Find `new GraphQLObjectType({ name: 'Query', fields: {...} })` roots.
pub(crate) fn collect_roots(
  node: TsNode,
  source: &str,
  file_path: &str,
  exported: &HashMap<String, Vec<FieldDef>>,
  indexed_files: &HashSet<String>,
  resolver: &HandlerResolver,
  locals: &HashMap<String, TsNode>,
  out: &mut GraphqlJsOutput,
) {
  if is_test_path(file_path) {
    return;
  }
  if node.kind() == "new_expression" {
    if let Some((op_type, fields_node)) = graphql_object_type(node, source) {
      let inline = parse_fields(fields_node, source, file_path, locals);
      let mut defs = inline;
      for spec in spread_requires(fields_node, source) {
        if let Some(target) = resolve_relative_file(file_path, &spec, indexed_files) {
          if let Some(more) = exported.get(&target) {
            defs.extend(more.iter().cloned());
          }
        }
      }
      for def in defs {
        emit_field(&op_type, &def, resolver, out);
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_roots(
      node.named_child(i).unwrap(),
      source,
      file_path,
      exported,
      indexed_files,
      resolver,
      locals,
      out,
    );
  }
}

fn emit_field(
  op_type: &str,
  def: &FieldDef,
  resolver: &HandlerResolver,
  out: &mut GraphqlJsOutput,
) {
  let qualifier = format!("{op_type}.{}", def.name);
  let gql_id = format!("gql:{qualifier}");
  push_file_node(&mut out.nodes, &def.file_path);
  if !out.nodes.iter().any(|n| n.id == gql_id) {
    out.nodes.push(Node {
      id: gql_id.clone(),
      kind: "gql".to_owned(),
      name: Some(qualifier),
      path: Some(def.file_path.clone()),
      line: Some(def.line),
    });
  }
  let file_id = format!("file:{}", def.file_path);
  if !out
    .edges
    .iter()
    .any(|e| e.kind == "DEFINES" && e.src == file_id && e.dst == gql_id)
  {
    out.edges.push(
      Edge::new(file_id, gql_id.clone(), "DEFINES", SCHEMA_CONFIDENCE)
        .observed(&def.file_path, def.line),
    );
  }

  let Some(target) = &def.resolver else {
    return;
  };
  let (fn_id, line) = match target {
    ResolverTarget::NewFn { id, name, line } => {
      if !out.nodes.iter().any(|n| n.id == *id) {
        out.nodes.push(Node {
          id: id.clone(),
          kind: "fn".to_owned(),
          name: Some(name.clone()),
          path: Some(def.file_path.clone()),
          line: Some(*line),
        });
      }
      (id.clone(), *line)
    }
    ResolverTarget::Identifier { name, line } => {
      let Some(id) = resolver.resolve(&def.file_path, name) else {
        return;
      };
      (id, *line)
    }
  };
  push_resolves(
    &mut out.nodes,
    &mut out.edges,
    op_type,
    &def.name,
    &fn_id,
    &def.file_path,
    line,
  );
}

fn push_file_node(nodes: &mut Vec<Node>, file_path: &str) {
  let id = format!("file:{file_path}");
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  let name = file_path.rsplit('/').next().unwrap_or(file_path).to_owned();
  nodes.push(Node {
    id,
    kind: "file".to_owned(),
    name: Some(name),
    path: Some(file_path.to_owned()),
    line: None,
  });
}

fn exported_object<'a>(node: TsNode<'a>, source: &str) -> Option<TsNode<'a>> {
  match node.kind() {
    "assignment_expression" => {
      let left = node.child_by_field_name("left")?;
      if !is_module_exports(left, source) {
        return None;
      }
      let value = node.child_by_field_name("right")?;
      (value.kind() == "object").then_some(value)
    }
    "export_statement" => {
      let value = node.child_by_field_name("value")?;
      (value.kind() == "object").then_some(value)
    }
    _ => None,
  }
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

fn graphql_object_type<'a>(node: TsNode<'a>, source: &str) -> Option<(String, TsNode<'a>)> {
  let ctor = node.child_by_field_name("constructor")?;
  let ctor_name = match ctor.kind() {
    "identifier" => node_text(ctor, source),
    "member_expression" => ctor
      .child_by_field_name("property")
      .map(|n| node_text(n, source))
      .unwrap_or_default(),
    _ => return None,
  };
  if ctor_name != "GraphQLObjectType" {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let options = args.named_child(0)?;
  if options.kind() != "object" {
    return None;
  }
  let op_type = object_literal(options, source, "name")?;
  if !OP_TYPES.contains(&op_type.as_str()) {
    return None;
  }
  let fields = object_value(options, source, "fields")?;
  Some((op_type, unwrap_fields(fields)))
}

fn unwrap_fields(node: TsNode) -> TsNode {
  match node.kind() {
    "arrow_function" | "function" | "function_expression" => node
      .child_by_field_name("body")
      .map(unwrap_fields)
      .unwrap_or(node),
    "parenthesized_expression" => node.named_child(0).map(unwrap_fields).unwrap_or(node),
    _ => node,
  }
}

fn parse_fields(
  object: TsNode,
  source: &str,
  file_path: &str,
  locals: &HashMap<String, TsNode>,
) -> Vec<FieldDef> {
  if object.kind() != "object" {
    return Vec::new();
  }
  let mut out = Vec::new();
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    let (name, value, line) = match child.kind() {
      "pair" => {
        let Some(name) = pair_key(child, source) else {
          continue;
        };
        let Some(value) = child.child_by_field_name("value") else {
          continue;
        };
        let line = line_number(child.start_position().row);
        (name, value, line)
      }
      "shorthand_property_identifier" => {
        let name = node_text(child, source);
        if name.is_empty() {
          continue;
        }
        let line = line_number(child.start_position().row);
        let value = locals
          .get(&name)
          .filter(|object| object.kind() == "object")
          .copied()
          .unwrap_or(child);
        (name, value, line)
      }
      _ => continue,
    };
    let resolver = resolver_from_value(value, &name, file_path, source, line, locals);
    out.push(FieldDef {
      name,
      file_path: file_path.to_owned(),
      line,
      resolver,
    });
  }
  out
}

fn resolver_from_value(
  value: TsNode,
  field: &str,
  file_path: &str,
  source: &str,
  field_line: u32,
  locals: &HashMap<String, TsNode>,
) -> Option<ResolverTarget> {
  if value.kind() == "object" {
    for i in 0..value.named_child_count() {
      let child = value.named_child(i).unwrap();
      match child.kind() {
        "method_definition" => {
          let Some(name) = child.child_by_field_name("name") else {
            continue;
          };
          if node_text(name, source) != "resolve" {
            continue;
          }
          return Some(new_resolver(
            &format!("{field}.resolve"),
            file_path,
            line_number(child.start_position().row),
          ));
        }
        "pair" => {
          let Some(name) = pair_key(child, source) else {
            continue;
          };
          if name != "resolve" {
            continue;
          }
          let Some(resolve_value) = child.child_by_field_name("value") else {
            continue;
          };
          return resolver_from_expr(
            resolve_value,
            &format!("{field}.resolve"),
            file_path,
            source,
            line_number(child.start_position().row),
            locals,
          );
        }
        _ => {}
      }
    }
    return None;
  }
  resolver_from_expr(value, field, file_path, source, field_line, locals)
}

fn resolver_from_expr(
  value: TsNode,
  resolver_name: &str,
  file_path: &str,
  source: &str,
  line: u32,
  locals: &HashMap<String, TsNode>,
) -> Option<ResolverTarget> {
  match value.kind() {
    "identifier" | "shorthand_property_identifier" => {
      let name = node_text(value, source);
      (!name.is_empty()).then_some(ResolverTarget::Identifier { name, line })
    }
    "arrow_function" | "function" | "function_expression" => {
      Some(new_resolver(resolver_name, file_path, line))
    }
    // `activityLog: queries.activityLog` where
    // `const queries = queryMixin({ commonResolve: (parent, args, context) => {} })`.
    // Query/mutation mixins assign `resolve: commonResolve` to the wrapper field,
    // so the mixin's `commonResolve` is the field resolver.
    "member_expression" => {
      let object = value.child_by_field_name("object")?;
      if object.kind() != "identifier" {
        return None;
      }
      let bound = locals.get(&node_text(object, source))?;
      if bound.kind() != "call_expression" {
        return None;
      }
      let function = bound.child_by_field_name("function")?;
      let mixin = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => function
          .child_by_field_name("property")
          .map(|n| node_text(n, source))
          .unwrap_or_default(),
        _ => return None,
      };
      if !mixin.ends_with("Mixin") {
        return None;
      }
      let args = bound.child_by_field_name("arguments")?;
      let options = args.named_child(0)?;
      if options.kind() != "object" {
        return None;
      }
      let common = object_value(options, source, "commonResolve")?;
      if !matches!(
        common.kind(),
        "arrow_function" | "function" | "function_expression"
      ) {
        return None;
      }
      Some(new_resolver(
        "commonResolve",
        file_path,
        line_number(common.start_position().row),
      ))
    }
    // `resolve: buildOrgRolesResolver({...})` — a factory call. The result must
    // be callable, so the factory is the node that implements the resolver and
    // carries the closure's CALLS.
    "call_expression" => {
      let function = value.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => function
          .child_by_field_name("property")
          .map(|n| node_text(n, source))
          .unwrap_or_default(),
        _ => return None,
      };
      // `getChildrenByFilteredParentQuery({ serviceType: XService,
      // methodName: 'getCreators' })` dispatches `service[methodName]` inside
      // the helper. The concrete resolver is `XService.getCreators`.
      if let Some(args) = value.child_by_field_name("arguments") {
        if let Some(options) = args.named_child(0) {
          if options.kind() == "object" {
            let service = object_ident(options, source, "serviceType");
            let method = object_literal(options, source, "methodName");
            if let (Some(service), Some(method)) = (service, method) {
              return Some(ResolverTarget::Identifier {
                name: format!("{service}.{method}"),
                line,
              });
            }
          }
        }
      }
      (!name.is_empty()).then_some(ResolverTarget::Identifier { name, line })
    }
    _ => None,
  }
}

fn new_resolver(name: &str, file_path: &str, line: u32) -> ResolverTarget {
  let name = name.to_owned();
  ResolverTarget::NewFn {
    id: format!("fn:{file_path}#{name}"),
    name,
    line,
  }
}

/// `...queryMixin({ extensions: { me: { resolve() {} } } })` — only the explicit
/// `extensions` map has unique operation names. `pickedQueries` / `pickedMutations`
/// generate shared names (`get`, `list`, `create`, …) that overwrite each other in
/// the assembled schema, so they are intentionally not expanded.
fn parse_mixin_extensions(
  object: TsNode,
  source: &str,
  file_path: &str,
  locals: &HashMap<String, TsNode>,
) -> Vec<FieldDef> {
  let mut out = Vec::new();
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "spread_element" {
      continue;
    }
    let Some(inner) = child.named_child(0) else {
      continue;
    };
    let call = match inner.kind() {
      "call_expression" => inner,
      "parenthesized_expression" => match inner.named_child(0) {
        Some(c) if c.kind() == "call_expression" => c,
        _ => continue,
      },
      _ => continue,
    };
    let Some(function) = call.child_by_field_name("function") else {
      continue;
    };
    let name = match function.kind() {
      "identifier" => node_text(function, source),
      "member_expression" => function
        .child_by_field_name("property")
        .map(|n| node_text(n, source))
        .unwrap_or_default(),
      _ => continue,
    };
    if !name.ends_with("Mixin") {
      continue;
    }
    let Some(args) = call.child_by_field_name("arguments") else {
      continue;
    };
    let Some(options) = args.named_child(0) else {
      continue;
    };
    if options.kind() != "object" {
      continue;
    }
    let Some(extensions) = object_value(options, source, "extensions") else {
      continue;
    };
    out.extend(parse_fields(extensions, source, file_path, locals));
  }
  out
}

fn is_test_path(file_path: &str) -> bool {
  let lower = file_path.to_ascii_lowercase();
  lower.starts_with("tests/")
    || lower.contains("/tests/")
    || lower.contains("/__tests__/")
    || lower.ends_with(".spec.js")
    || lower.ends_with(".spec.ts")
    || lower.ends_with(".spec.jsx")
    || lower.ends_with(".spec.tsx")
    || lower.ends_with(".test.js")
    || lower.ends_with(".test.ts")
    || lower.ends_with(".test.jsx")
    || lower.ends_with(".test.tsx")
}

fn spread_requires(object: TsNode, source: &str) -> Vec<String> {
  let mut out = Vec::new();
  if object.kind() != "object" {
    return out;
  }
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "spread_element" {
      continue;
    }
    let Some(inner) = child.named_child(0) else {
      continue;
    };
    if let Some(spec) = require_call_spec(inner, source) {
      out.push(spec);
    }
  }
  out
}

fn require_call_spec(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "call_expression" => {
      let function = node.child_by_field_name("function")?;
      if function.kind() != "identifier" || node_text(function, source) != "require" {
        return None;
      }
      let args = node.child_by_field_name("arguments")?;
      args
        .named_child(0)
        .and_then(|arg| string_literal_text(arg, source))
    }
    "member_expression" => {
      let object = node.child_by_field_name("object")?;
      require_call_spec(object, source)
    }
    "parenthesized_expression" => node
      .named_child(0)
      .and_then(|inner| require_call_spec(inner, source)),
    _ => None,
  }
}

pub(crate) fn resolve_relative_file(
  from_file: &str,
  specifier: &str,
  indexed_files: &HashSet<String>,
) -> Option<String> {
  if !specifier.starts_with('.') {
    return None;
  }
  let base = normalize_join(parent_dir(from_file), specifier);
  let candidates = [
    base.clone(),
    format!("{base}.js"),
    format!("{base}.ts"),
    format!("{base}.jsx"),
    format!("{base}.tsx"),
    format!("{base}.mjs"),
    format!("{base}.cjs"),
    format!("{base}/index.js"),
    format!("{base}/index.ts"),
  ];
  candidates
    .into_iter()
    .find(|candidate| indexed_files.contains(candidate))
}

fn parent_dir(file: &str) -> &str {
  file.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

fn normalize_join(parent: &str, specifier: &str) -> String {
  let mut parts: Vec<&str> = parent.split('/').filter(|s| !s.is_empty()).collect();
  for part in specifier.split('/') {
    match part {
      "" | "." => {}
      ".." => {
        parts.pop();
      }
      other => parts.push(other),
    }
  }
  parts.join("/")
}

fn object_value<'a>(object: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    if pair_key(child, source).as_deref() == Some(key) {
      return child.child_by_field_name("value");
    }
  }
  None
}

fn object_literal(object: TsNode, source: &str, key: &str) -> Option<String> {
  object_value(object, source, key).and_then(|value| string_literal_text(value, source))
}

fn object_ident(object: TsNode, source: &str, key: &str) -> Option<String> {
  let value = object_value(object, source, key)?;
  (value.kind() == "identifier").then(|| node_text(value, source))
}

fn pair_key(pair: TsNode, source: &str) -> Option<String> {
  let key = pair.child_by_field_name("key")?;
  match key.kind() {
    "identifier" | "property_identifier" => {
      let text = node_text(key, source);
      (!text.is_empty()).then_some(text)
    }
    "string" => string_literal_text(key, source),
    _ => None,
  }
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
