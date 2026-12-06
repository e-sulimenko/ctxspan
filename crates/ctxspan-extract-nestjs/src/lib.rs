mod parse;

use std::collections::HashMap;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.90;

const HTTP_DECORATORS: &[(&str, &str)] = &[
  ("Get", "GET"),
  ("Post", "POST"),
  ("Put", "PUT"),
  ("Patch", "PATCH"),
  ("Delete", "DELETE"),
];

const SKIP_DECORATORS: &[&str] = &["Query", "Mutation", "Resolver", "Subscription"];

/// Path argument of `@Controller` / `@Get` / `@Post` / …
///
/// `Missing` is valid Nest (`@Post()`, `@Controller()` → `/`). `Unresolved` means
/// an argument was present but not a string we can resolve — do not emit `route:METHOD /`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PathArg {
  Missing,
  Literal(String),
  Unresolved,
}

impl PathArg {
  fn as_joined_part(&self) -> Option<&str> {
    match self {
      PathArg::Missing => Some(""),
      PathArg::Literal(s) => Some(s),
      PathArg::Unresolved => None,
    }
  }
}

/// Unique `(Type, member)` string values from `enum` / const objects in the indexed tree.
/// Ambiguous keys (two different literals) stay unresolved — no fake `route:METHOD /`.
#[derive(Debug, Default)]
struct PathSymbols {
  members: HashMap<(String, String), Option<String>>,
}

impl PathSymbols {
  fn insert(&mut self, ty: String, member: String, value: String) {
    let key = (ty, member);
    match self.members.get(&key) {
      None => {
        self.members.insert(key, Some(value));
      }
      Some(Some(old)) if old == &value => {}
      Some(_) => {
        self.members.insert(key, None);
      }
    }
  }

  fn get(&self, ty: &str, member: &str) -> Option<&str> {
    self
      .members
      .get(&(ty.to_owned(), member.to_owned()))
      .and_then(|v| v.as_deref())
  }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NestJsRoutesExtractor;

impl Extractor for NestJsRoutesExtractor {
  fn name(&self) -> &str {
    "nestjs-routes"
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

    let global_prefix = parsed.iter().find_map(|(_file_path, source, tree)| {
      let root = tree.root_node();
      find_global_prefix(root, source, root)
    });

    let mut symbols = PathSymbols::default();
    for (_file_path, source, tree) in &parsed {
      collect_path_symbols(tree.root_node(), source, &mut symbols);
    }

    let index_by_path: HashMap<String, usize> = parsed
      .iter()
      .enumerate()
      .map(|(index, (file_path, _, _))| (file_path.clone(), index))
      .collect();

    // Controllers are emitted per file against the global prefix/symbols; the
    // concatenation below keeps the sequential first-wins order. Only the parse
    // phase advances progress, so the file counter is not counted twice.
    let quiet_ctx = ctx.clone().with_progress(None);
    let parts = quiet_ctx.map_files(&ts_files, |_, relative| {
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let index = index_by_path[&file_path];
      let (file_path, source, tree) = &parsed[index];
      let root = tree.root_node();
      let mut nodes = Vec::new();
      let mut edges = Vec::new();
      collect_controllers(
        root,
        source,
        file_path,
        root,
        global_prefix.as_deref(),
        &resolver,
        &symbols,
        &mut nodes,
        &mut edges,
      );
      Ok((nodes, edges))
    })?;

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (part_nodes, part_edges) in parts {
      nodes.extend(part_nodes);
      edges.extend(part_edges);
    }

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

  fn resolve(&self, file_path: &str, class_method: &str) -> Option<String> {
    if let Some(id) = self
      .by_path_name
      .get(&(file_path.to_owned(), class_method.to_owned()))
    {
      return Some(id.clone());
    }
    let matches = self.by_name.get(class_method)?;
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

fn find_global_prefix(node: TsNode, source: &str, file_root: TsNode) -> Option<String> {
  if let Some(prefix) = parse_set_global_prefix(node, source, file_root) {
    return Some(prefix);
  }
  for i in 0..node.named_child_count() {
    if let Some(prefix) = find_global_prefix(node.named_child(i).unwrap(), source, file_root) {
      return Some(prefix);
    }
  }
  None
}

fn parse_set_global_prefix(node: TsNode, source: &str, file_root: TsNode) -> Option<String> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => node_text(function.child_by_field_name("property")?, source),
    _ => return None,
  };
  if name != "setGlobalPrefix" {
    return None;
  }
  let first = node.child_by_field_name("arguments")?.named_child(0)?;
  if let Some(literal) = string_literal_text(first, source) {
    return Some(literal);
  }
  if first.kind() != "identifier" {
    return None;
  }
  lookup_same_file_string(file_root, source, &node_text(first, source))
}

fn lookup_same_file_string(node: TsNode, source: &str, name: &str) -> Option<String> {
  if node.kind() == "variable_declarator" {
    if let Some(binding) = node.child_by_field_name("name") {
      if binding.kind() == "identifier" && node_text(binding, source) == name {
        if let Some(value) = node.child_by_field_name("value") {
          if let Some(literal) = string_literal_text(value, source) {
            return Some(literal);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(literal) = lookup_same_file_string(node.named_child(i).unwrap(), source, name) {
      return Some(literal);
    }
  }
  None
}

fn collect_path_symbols(node: TsNode, source: &str, symbols: &mut PathSymbols) {
  match node.kind() {
    "enum_declaration" => collect_enum_members(node, source, symbols),
    "variable_declarator" => collect_const_object_members(node, source, symbols),
    _ => {}
  }
  for i in 0..node.named_child_count() {
    collect_path_symbols(node.named_child(i).unwrap(), source, symbols);
  }
}

fn collect_enum_members(node: TsNode, source: &str, symbols: &mut PathSymbols) {
  let Some(name) = node
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())
  else {
    return;
  };
  let Some(body) = node.child_by_field_name("body") else {
    return;
  };
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if let Some((member_name, value)) = enum_member_string(member, source) {
      symbols.insert(name.clone(), member_name, value);
    }
  }
}

fn enum_member_string(member: TsNode, source: &str) -> Option<(String, String)> {
  if !matches!(member.kind(), "enum_assignment" | "enum_member") {
    return None;
  }
  let member_name = member
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
    .filter(|s| !s.is_empty())?;
  let value = member
    .child_by_field_name("value")
    .and_then(|v| string_literal_text(v, source))?;
  Some((member_name, value))
}

fn collect_const_object_members(node: TsNode, source: &str, symbols: &mut PathSymbols) {
  let Some(binding) = node.child_by_field_name("name") else {
    return;
  };
  if binding.kind() != "identifier" {
    return;
  }
  let name = node_text(binding, source);
  if name.is_empty() {
    return;
  }
  let Some(value) = node.child_by_field_name("value") else {
    return;
  };
  let value = unwrap_ts_value(value);
  if value.kind() != "object" {
    return;
  }
  for i in 0..value.named_child_count() {
    let pair = value.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let Some(key) = pair.child_by_field_name("key") else {
      continue;
    };
    let key_text = node_text(key, source);
    let key_text = key_text.trim_matches(|c| c == '"' || c == '\'').to_owned();
    if key_text.is_empty() {
      continue;
    }
    let Some(val) = pair.child_by_field_name("value") else {
      continue;
    };
    let Some(literal) = string_literal_text(unwrap_ts_value(val), source) else {
      continue;
    };
    symbols.insert(name.clone(), key_text, literal);
  }
}

fn unwrap_ts_value(mut node: TsNode) -> TsNode {
  loop {
    match node.kind() {
      "as_expression" | "type_assertion" | "parenthesized_expression" | "satisfies_expression" => {
        if let Some(inner) = node
          .child_by_field_name("value")
          .or_else(|| node.named_child(0))
        {
          node = inner;
          continue;
        }
      }
      _ => {}
    }
    break;
  }
  node
}

fn collect_controllers(
  node: TsNode,
  source: &str,
  file_path: &str,
  file_root: TsNode,
  global_prefix: Option<&str>,
  resolver: &HandlerResolver,
  symbols: &PathSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "class_declaration" {
    extract_controller_class(
      node,
      source,
      file_path,
      file_root,
      global_prefix,
      resolver,
      symbols,
      nodes,
      edges,
    );
  }
  for i in 0..node.named_child_count() {
    collect_controllers(
      node.named_child(i).unwrap(),
      source,
      file_path,
      file_root,
      global_prefix,
      resolver,
      symbols,
      nodes,
      edges,
    );
  }
}

fn extract_controller_class(
  class: TsNode,
  source: &str,
  file_path: &str,
  file_root: TsNode,
  global_prefix: Option<&str>,
  resolver: &HandlerResolver,
  symbols: &PathSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(controller_arg) = class_controller_path(class, source, file_root, symbols) else {
    return;
  };
  let Some(controller_path) = controller_arg.as_joined_part() else {
    return;
  };
  let Some(class_name) = class
    .child_by_field_name("name")
    .map(|n| node_text(n, source))
  else {
    return;
  };
  let Some(body) = class.child_by_field_name("body") else {
    return;
  };

  let mut pending_decorators = Vec::new();
  for i in 0..body.named_child_count() {
    let member = body.named_child(i).unwrap();
    if member.kind() == "decorator" {
      pending_decorators.push(member);
      continue;
    }
    // A comment between decorators is trivia, not a member boundary:
    // `@Post(...)` … `// @TODO` … `@ApiOkResponse(...)` still decorates the
    // method below it (pipeline-manager lost three POST routes to this).
    if member.kind() == "comment" {
      continue;
    }
    if member.kind() != "method_definition" {
      pending_decorators.clear();
      continue;
    }
    let method_name = member
      .child_by_field_name("name")
      .map(|n| node_text(n, source));
    let Some(method_name) = method_name else {
      pending_decorators.clear();
      continue;
    };
    if method_name == "constructor" {
      pending_decorators.clear();
      continue;
    }
    let http_route = method_http_route_from(&pending_decorators, source, file_root, symbols);
    pending_decorators.clear();
    let Some((http_method, method_arg, line)) = http_route else {
      continue;
    };
    let Some(method_path) = method_arg.as_joined_part() else {
      continue;
    };
    let path = join_http_path(&[global_prefix.unwrap_or(""), controller_path, method_path]);
    let class_method = format!("{class_name}.{method_name}");
    let Some(fn_id) = resolver.resolve(file_path, &class_method) else {
      continue;
    };
    push_route(nodes, edges, &http_method, &path, &fn_id, file_path, line);
  }
}

fn class_controller_path(
  class: TsNode,
  source: &str,
  file_root: TsNode,
  symbols: &PathSymbols,
) -> Option<PathArg> {
  if let Some(path) = controller_path_on(class, source, file_root, symbols) {
    return Some(path);
  }
  let parent = class.parent()?;
  if parent.kind() == "export_statement" {
    return controller_path_on(parent, source, file_root, symbols);
  }
  None
}

fn controller_path_on(
  node: TsNode,
  source: &str,
  file_root: TsNode,
  symbols: &PathSymbols,
) -> Option<PathArg> {
  for decorator in iter_decorators(node) {
    let Some((name, arg)) = decorator_call(decorator, source, file_root, symbols) else {
      continue;
    };
    if name == "Controller" {
      return Some(arg);
    }
  }
  None
}

fn method_http_route_from(
  decorators: &[TsNode],
  source: &str,
  file_root: TsNode,
  symbols: &PathSymbols,
) -> Option<(String, PathArg, u32)> {
  for decorator in decorators {
    let Some((name, arg)) = decorator_call(*decorator, source, file_root, symbols) else {
      continue;
    };
    if SKIP_DECORATORS.contains(&name.as_str()) {
      return None;
    }
    if let Some(http) = http_method(&name) {
      return Some((http, arg, decorator_evidence_line(*decorator, source)));
    }
  }
  None
}

fn decorator_evidence_line(decorator: TsNode, source: &str) -> u32 {
  let Some(inner) = decorator.named_child(0) else {
    return line_number(decorator.start_position().row);
  };
  if inner.kind() == "call_expression" {
    if let Some(args) = inner.child_by_field_name("arguments") {
      if let Some(first) = args.named_child(0) {
        if let Some(lit) = path_literal_node(first, source) {
          return line_number(lit.start_position().row);
        }
        return line_number(first.start_position().row);
      }
    }
  }
  line_number(decorator.start_position().row)
}

fn path_literal_node<'a>(node: TsNode<'a>, source: &str) -> Option<TsNode<'a>> {
  match node.kind() {
    "string" | "template_string" => Some(node),
    "object" => {
      for i in 0..node.named_child_count() {
        let child = node.named_child(i).unwrap();
        if child.kind() != "pair" {
          continue;
        }
        let Some(key) = child.child_by_field_name("key") else {
          continue;
        };
        let key_text = node_text(key, source);
        let key_text = key_text.trim_matches(|c| c == '"' || c == '\'');
        if key_text != "path" {
          continue;
        }
        let value = child.child_by_field_name("value")?;
        return path_literal_node(value, source).or(Some(value));
      }
      None
    }
    _ => None,
  }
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

fn decorator_call(
  decorator: TsNode,
  source: &str,
  file_root: TsNode,
  symbols: &PathSymbols,
) -> Option<(String, PathArg)> {
  let inner = decorator.named_child(0)?;
  match inner.kind() {
    "identifier" => Some((node_text(inner, source), PathArg::Missing)),
    "call_expression" => {
      let function = inner.child_by_field_name("function")?;
      let name = match function.kind() {
        "identifier" => node_text(function, source),
        "member_expression" => node_text(function.child_by_field_name("property")?, source),
        _ => return None,
      };
      let arg = match inner
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(0))
      {
        Some(first) => resolve_path_arg(first, source, file_root, symbols),
        None => PathArg::Missing,
      };
      Some((name, arg))
    }
    _ => None,
  }
}

fn resolve_path_arg(
  node: TsNode,
  source: &str,
  file_root: TsNode,
  symbols: &PathSymbols,
) -> PathArg {
  if let Some(literal) = string_literal_text(node, source) {
    return PathArg::Literal(literal);
  }
  match node.kind() {
    "identifier" => match lookup_same_file_string(file_root, source, &node_text(node, source)) {
      Some(literal) => PathArg::Literal(literal),
      None => PathArg::Unresolved,
    },
    "template_string" => resolve_template_string(node, source, file_root, symbols),
    "member_expression" => resolve_member_path(node, source, symbols),
    "object" => object_controller_path(node, source),
    _ => PathArg::Unresolved,
  }
}

fn object_controller_path(object: TsNode, source: &str) -> PathArg {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    let Some(key) = child.child_by_field_name("key") else {
      continue;
    };
    let key_text = node_text(key, source);
    let key_text = key_text.trim_matches(|c| c == '"' || c == '\'');
    if key_text != "path" {
      continue;
    }
    let Some(value) = child.child_by_field_name("value") else {
      return PathArg::Unresolved;
    };
    if let Some(literal) = string_literal_text(value, source) {
      return PathArg::Literal(literal);
    }
    return PathArg::Unresolved;
  }
  PathArg::Missing
}

fn resolve_member_path(node: TsNode, source: &str, symbols: &PathSymbols) -> PathArg {
  let Some(object) = node.child_by_field_name("object") else {
    return PathArg::Unresolved;
  };
  let Some(property) = node.child_by_field_name("property") else {
    return PathArg::Unresolved;
  };
  if object.kind() != "identifier" {
    return PathArg::Unresolved;
  }
  let ty = node_text(object, source);
  let member = node_text(property, source);
  match symbols.get(&ty, &member) {
    Some(literal) => PathArg::Literal(literal.to_owned()),
    None => PathArg::Unresolved,
  }
}

fn resolve_template_string(
  node: TsNode,
  source: &str,
  file_root: TsNode,
  symbols: &PathSymbols,
) -> PathArg {
  let mut out = String::new();
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    match child.kind() {
      "string_fragment" | "escape_sequence" => {
        out.push_str(&node_text(child, source));
      }
      "template_substitution" => {
        let Some(expr) = child.named_child(0) else {
          return PathArg::Unresolved;
        };
        match resolve_path_arg(expr, source, file_root, symbols) {
          PathArg::Literal(part) => out.push_str(&part),
          PathArg::Missing | PathArg::Unresolved => return PathArg::Unresolved,
        }
      }
      _ => return PathArg::Unresolved,
    }
  }
  PathArg::Literal(out)
}

fn http_method(name: &str) -> Option<String> {
  HTTP_DECORATORS
    .iter()
    .find(|(ident, _)| *ident == name)
    .map(|(_, method)| (*method).to_owned())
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

fn push_route(
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
  method: &str,
  path: &str,
  fn_id: &str,
  file_path: &str,
  line: u32,
) {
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
  if edges
    .iter()
    .any(|e| e.src == route_id && e.dst == fn_id && e.kind == "HANDLES")
  {
    return;
  }
  edges.push(Edge::new(route_id, fn_id, "HANDLES", CONFIDENCE).observed(file_path, line));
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
  use std::sync::atomic::{AtomicU64, Ordering};

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-nestjs-extract-{}-{}-{}",
      std::process::id(),
      COUNTER.fetch_add(1, Ordering::Relaxed),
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
    let result = NestJsRoutesExtractor.extract(&ctx).unwrap();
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

  fn has_route(result: &ExtractResult, route: &str) -> bool {
    result.nodes.iter().any(|n| n.id == route)
  }

  #[test]
  fn controller_post_and_get_param() {
    let seed = vec![
      seed_fn(
        "fn:src/users.controller.ts#UsersController.create",
        "UsersController.create",
        "src/users.controller.ts",
      ),
      seed_fn(
        "fn:src/users.controller.ts#UsersController.findOne",
        "UsersController.findOne",
        "src/users.controller.ts",
      ),
    ];
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}

  @Get(':id')
  findOne() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(handles(
      &result,
      "route:GET /users/:id",
      "fn:src/users.controller.ts#UsersController.findOne"
    ));
  }

  #[test]
  fn decorator_stack_with_comments_still_emits_route() {
    // A comment between decorators must not break the pending-decorator list:
    // pipeline-manager has `@Post('/pipelines')` … `// @TODO` … `@ApiOkResponse()`
    // before the handler, and those three routes used to disappear.
    let seed = vec![
      seed_fn(
        "fn:src/api.controller.ts#ApiController.createPipeline",
        "ApiController.createPipeline",
        "src/api.controller.ts",
      ),
      seed_fn(
        "fn:src/api.controller.ts#ApiController.getPipelineStatus",
        "ApiController.getPipelineStatus",
        "src/api.controller.ts",
      ),
    ];
    let source = r#"
@Controller('api/v1')
export class ApiController {
  @Post('/pipelines')
  @ApiOperation({ summary: 'Create pipeline' })
  @UseGuards(AuthByTokenGuard)
  // @TODO(ikos): swagger is not wired yet
  // @ApiBody({ type: PipelineInputDTO })
  @ApiOkResponse({ type: PipelineCreateOutputDTO })
  @ApiUnauthorizedResponse({ description: 'Unauthorized' })
  public async createPipeline(@Body() data: unknown): Promise<PipelineCreateOutputDTO> {
    return data;
  }

  @Get('/pipelines/:id/status')
  @ApiOkResponse({ type: PipelineStatusOutputDTO })
  public async getPipelineStatus(@Param('id') id: string): Promise<PipelineStatusOutputDTO> {
    return id;
  }
}
"#;
    let result = extract_with_seed(&[("src/api.controller.ts", source)], &seed);
    assert!(has_route(&result, "route:POST /api/v1/pipelines"));
    assert!(has_route(&result, "route:GET /api/v1/pipelines/:id/status"));
  }

  #[test]
  fn controller_object_path_literal() {
    let seed = vec![seed_fn(
      "fn:src/auth.controller.ts#AuthController.login",
      "AuthController.login",
      "src/auth.controller.ts",
    )];
    let source = r#"
@Controller({
  path: 'auth',
  version: '1',
})
export class AuthController {
  @Post('email/login')
  login() {}
}
"#;
    let result = extract_with_seed(&[("src/auth.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /auth/email/login",
      "fn:src/auth.controller.ts#AuthController.login"
    ));
  }

  #[test]
  fn set_global_prefix() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/main.ts",
          "async function bootstrap(app) { app.setGlobalPrefix('api'); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /api/users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }

  #[test]
  fn set_global_prefix_same_file_identifier() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/main.ts",
          "const prefix = 'api';\nasync function bootstrap(app) { app.setGlobalPrefix(prefix); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /api/users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }

  #[test]
  fn set_global_prefix_imported_identifier_skipped() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        ("src/config.ts", "export const prefix = 'api';"),
        (
          "src/main.ts",
          "import { prefix } from './config';\nasync function bootstrap(app) { app.setGlobalPrefix(prefix); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(!result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
  }

  #[test]
  fn set_global_prefix_member_expression_skipped() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/main.ts",
          "const config = { api: 'api' };\nasync function bootstrap(app) { app.setGlobalPrefix(config.api); }",
        ),
        (
          "src/users.controller.ts",
          "@Controller('users')\nexport class UsersController {\n  @Post()\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(!result.nodes.iter().any(|n| n.id == "route:POST /api/users"));
  }

  #[test]
  fn skips_graphql_query() {
    let seed = vec![seed_fn(
      "fn:src/users.resolver.ts#UsersResolver.users",
      "UsersResolver.users",
      "src/users.resolver.ts",
    )];
    let source = r#"
@Resolver()
export class UsersResolver {
  @Query()
  users() {}
}
"#;
    let result = extract_with_seed(&[("src/users.resolver.ts", source)], &seed);
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_without_seed() {
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &[]);
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_bare_method_name() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    // resolver must not match a different class method named create in another file
    // (this test: seed uses Class.method; extractor also uses Class.method)
    let source = r#"
@Controller('users')
export class UsersController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }

  #[test]
  fn empty_controller_and_get_emits_slash() {
    let seed = vec![seed_fn(
      "fn:src/app.controller.ts#AppController.health",
      "AppController.health",
      "src/app.controller.ts",
    )];
    let source = r#"
@Controller()
export class AppController {
  @Get()
  health() {}
}
"#;
    let result = extract_with_seed(&[("src/app.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /",
      "fn:src/app.controller.ts#AppController.health"
    ));
  }

  #[test]
  fn bare_controller_and_post_emits_slash() {
    let seed = vec![seed_fn(
      "fn:src/app.controller.ts#AppController.create",
      "AppController.create",
      "src/app.controller.ts",
    )];
    let source = r#"
@Controller
export class AppController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/app.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /",
      "fn:src/app.controller.ts#AppController.create"
    ));
  }

  #[test]
  fn unresolved_template_does_not_emit_slash() {
    let seed = vec![
      seed_fn(
        "fn:src/webhooks.controller.ts#WebhooksController.google",
        "WebhooksController.google",
        "src/webhooks.controller.ts",
      ),
      seed_fn(
        "fn:src/webhooks.controller.ts#WebhooksController.microsoft",
        "WebhooksController.microsoft",
        "src/webhooks.controller.ts",
      ),
    ];
    let source = r#"
@Controller()
export class WebhooksController {
  @Post(`${ApiPath.Webhooks}/google/messaging`)
  google() {}

  @Post(`${ApiPath.Webhooks}/microsoft/messaging`)
  microsoft() {}
}
"#;
    let result = extract_with_seed(&[("src/webhooks.controller.ts", source)], &seed);
    assert!(!has_route(&result, "route:POST /"));
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn unresolved_ident_does_not_emit_slash() {
    let seed = vec![seed_fn(
      "fn:src/webhooks.controller.ts#WebhooksController.create",
      "WebhooksController.create",
      "src/webhooks.controller.ts",
    )];
    let source = r#"
import { PATH } from './paths';
@Controller()
export class WebhooksController {
  @Post(PATH)
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/webhooks.controller.ts", source)], &seed);
    assert!(!has_route(&result, "route:POST /"));
    assert!(result.edges.is_empty());
  }

  #[test]
  fn unresolved_controller_skips_class() {
    let seed = vec![seed_fn(
      "fn:src/webhooks.controller.ts#WebhooksController.create",
      "WebhooksController.create",
      "src/webhooks.controller.ts",
    )];
    let source = r#"
@Controller(`${ApiPath.Emailing}/unsubscribe`)
export class WebhooksController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/webhooks.controller.ts", source)], &seed);
    assert!(!has_route(&result, "route:POST /"));
    assert!(result.edges.is_empty());
  }

  #[test]
  fn unresolved_method_skips_only_that_method() {
    let seed = vec![
      seed_fn(
        "fn:src/hooks.controller.ts#HooksController.health",
        "HooksController.health",
        "src/hooks.controller.ts",
      ),
      seed_fn(
        "fn:src/hooks.controller.ts#HooksController.google",
        "HooksController.google",
        "src/hooks.controller.ts",
      ),
    ];
    let source = r#"
@Controller('hooks')
export class HooksController {
  @Get('health')
  health() {}

  @Post(`${ApiPath.Webhooks}/google`)
  google() {}
}
"#;
    let result = extract_with_seed(&[("src/hooks.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:GET /hooks/health",
      "fn:src/hooks.controller.ts#HooksController.health"
    ));
    assert!(!has_route(&result, "route:POST /"));
    assert!(!has_route(&result, "route:POST /hooks"));
    assert!(!result.edges.iter().any(|e| e.src.starts_with("route:POST")));
  }

  #[test]
  fn same_file_const_ident_path() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let source = r#"
const PATH = '/foo';
@Controller()
export class UsersController {
  @Post(PATH)
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /foo",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(!has_route(&result, "route:POST /"));
  }

  #[test]
  fn same_file_controller_const_and_empty_post() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let source = r#"
const BASE = 'users';
@Controller(BASE)
export class UsersController {
  @Post()
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /users",
      "fn:src/users.controller.ts#UsersController.create"
    ));
  }

  #[test]
  fn same_file_template_of_literals() {
    let seed = vec![seed_fn(
      "fn:src/users.controller.ts#UsersController.create",
      "UsersController.create",
      "src/users.controller.ts",
    )];
    let source = r#"
const prefix = 'api';
@Controller()
export class UsersController {
  @Post(`${prefix}/x`)
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/users.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /api/x",
      "fn:src/users.controller.ts#UsersController.create"
    ));
    assert!(!has_route(&result, "route:POST /"));
  }

  #[test]
  fn static_template_without_substitution() {
    let seed = vec![seed_fn(
      "fn:src/webhooks.controller.ts#WebhooksController.create",
      "WebhooksController.create",
      "src/webhooks.controller.ts",
    )];
    let source = r#"
@Controller()
export class WebhooksController {
  @Post(`/webhooks/google`)
  create() {}
}
"#;
    let result = extract_with_seed(&[("src/webhooks.controller.ts", source)], &seed);
    assert!(handles(
      &result,
      "route:POST /webhooks/google",
      "fn:src/webhooks.controller.ts#WebhooksController.create"
    ));
    assert!(!has_route(&result, "route:POST /"));
  }

  #[test]
  fn workspace_enum_member_in_template() {
    let seed = vec![
      seed_fn(
        "fn:src/webhooks.controller.ts#WebhooksController.google",
        "WebhooksController.google",
        "src/webhooks.controller.ts",
      ),
      seed_fn(
        "fn:src/unsubscribe.controller.ts#UnsubscribeController.handle",
        "UnsubscribeController.handle",
        "src/unsubscribe.controller.ts",
      ),
    ];
    let result = extract_with_seed(
      &[
        (
          "packages/shared/src/ApiPath.ts",
          "export enum ApiPath {\n  Webhooks = 'webhooks',\n  Emailing = 'emailing',\n}\n",
        ),
        (
          "src/webhooks.controller.ts",
          "import { ApiPath } from 'twenty-shared/types';\n@Controller()\nexport class WebhooksController {\n  @Post(`${ApiPath.Webhooks}/google/messaging`)\n  google() {}\n}\n",
        ),
        (
          "src/unsubscribe.controller.ts",
          "import { ApiPath } from 'twenty-shared/types';\n@Controller(`${ApiPath.Emailing}/unsubscribe`)\nexport class UnsubscribeController {\n  @Post()\n  handle() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /webhooks/google/messaging",
      "fn:src/webhooks.controller.ts#WebhooksController.google"
    ));
    assert!(handles(
      &result,
      "route:POST /emailing/unsubscribe",
      "fn:src/unsubscribe.controller.ts#UnsubscribeController.handle"
    ));
    assert!(!has_route(&result, "route:POST /"));
  }

  #[test]
  fn workspace_const_object_member() {
    let seed = vec![seed_fn(
      "fn:src/hooks.controller.ts#HooksController.create",
      "HooksController.create",
      "src/hooks.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/paths.ts",
          "export const ApiPath = { Webhooks: 'webhooks' } as const;\n",
        ),
        (
          "src/hooks.controller.ts",
          "import { ApiPath } from './paths';\n@Controller('hooks')\nexport class HooksController {\n  @Post(`${ApiPath.Webhooks}/google`)\n  create() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(handles(
      &result,
      "route:POST /hooks/webhooks/google",
      "fn:src/hooks.controller.ts#HooksController.create"
    ));
  }

  #[test]
  fn ambiguous_enum_member_stays_unresolved() {
    let seed = vec![seed_fn(
      "fn:src/webhooks.controller.ts#WebhooksController.google",
      "WebhooksController.google",
      "src/webhooks.controller.ts",
    )];
    let result = extract_with_seed(
      &[
        (
          "a.ts",
          "export enum ApiPath { Webhooks = 'webhooks' }\n",
        ),
        (
          "b.ts",
          "export enum ApiPath { Webhooks = 'other' }\n",
        ),
        (
          "src/webhooks.controller.ts",
          "@Controller()\nexport class WebhooksController {\n  @Post(`${ApiPath.Webhooks}/google`)\n  google() {}\n}\n",
        ),
      ],
      &seed,
    );
    assert!(!has_route(&result, "route:POST /"));
    assert!(result.edges.is_empty());
  }
}
