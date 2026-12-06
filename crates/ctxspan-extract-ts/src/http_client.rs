use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::fn_id;
use crate::parse::{is_graphql_file, is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.70;
pub const CONFIDENCE_PROPAGATED: f32 = 0.65;
/// `fetch('/x')` without an explicit method is GET by default.
pub const CONFIDENCE_DEFAULTED: f32 = 0.65;

const AXIOS_METHODS: &[(&str, &str)] = &[
  ("get", "GET"),
  ("post", "POST"),
  ("put", "PUT"),
  ("delete", "DELETE"),
  ("patch", "PATCH"),
];

const GQL_TAGS: &[&str] = &["gql", "graphql"];
const GQL_HOOKS: &[&str] = &[
  "useQuery",
  "useMutation",
  "useSubscription",
  "useLazyQuery",
  "useSuspenseQuery",
  "graphql",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct HttpClientExtractor;

impl Extractor for HttpClientExtractor {
  fn name(&self) -> &str {
    "http-client"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| {
        matches!(
          path.extension().and_then(|ext| ext.to_str()),
          Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs")
        )
      })
      .cloned()
      .collect()
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let seed_ids: HashSet<String> = ctx.seed_nodes.iter().map(|n| n.id.clone()).collect();
    let routes = RouteIndex::from_seed(&ctx.seed_nodes);

    let mut graphql_ops: HashMap<String, Option<(String, Option<String>)>> = HashMap::new();
    for relative in &ctx.files {
      if !is_graphql_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      graphql_ops.insert(file_path, parse_gql_op(&source));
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
        let file_path = relative.to_string_lossy().replace('\\', "/");
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_source(&source, &file_path)?;
        Ok((file_path, source, tree))
      })?;

    let mut documents = DocumentSymbols::default();
    for (file_path, source, tree) in &parsed {
      collect_document_symbols(tree.root_node(), source, file_path, &mut documents);
      collect_graphql_file_bindings(
        tree.root_node(),
        source,
        file_path,
        &graphql_ops,
        &mut documents,
      );
    }

    let (mut nodes, gql_edges) = seed_gql_from_documents(&documents, &seed_ids);
    let mut gql = GqlIndex::from_seed(&ctx.seed_nodes);
    gql.add_nodes(&nodes);

    let mut edges = gql_edges;
    let mut http_calls: HashSet<String> = HashSet::new();
    for (file_path, source, tree) in &parsed {
      collect_calls(
        tree.root_node(),
        source,
        file_path,
        tree.root_node(),
        &seed_ids,
        &routes,
        &gql,
        &documents,
        &mut nodes,
        &mut http_calls,
        &mut edges,
      );
    }

    for _ in 0..5 {
      let mut added = 0;
      let targets = name_to_http_targets(&ctx.seed_nodes, &edges);
      if targets.is_empty() {
        break;
      }
      for (file_path, source, tree) in &parsed {
        added += collect_propagated_calls(
          tree.root_node(),
          source,
          file_path,
          &seed_ids,
          &targets,
          &mut edges,
        );
      }
      if added == 0 {
        break;
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

/// Unique `export const Name = gql`…`` across indexed files (`*Document` or other unique name).
/// Two different templates for the same name stay unresolved — no fake `gql:`.
#[derive(Debug, Default)]
struct DocumentSymbols {
  members: HashMap<String, Option<(String, String, Option<u32>)>>,
  /// `Type.field` → every operation name the author wrote for that field.
  /// Several documents can share a root field (`result`), so this is a set.
  op_names: HashMap<String, BTreeSet<String>>,
}

impl DocumentSymbols {
  fn insert_op(
    &mut self,
    name: String,
    op: String,
    op_name: Option<String>,
    file_path: String,
    line: Option<u32>,
  ) {
    match self.members.get(&name) {
      None => {
        self
          .members
          .insert(name, Some((op.clone(), file_path, line)));
        if let Some(op_name) = op_name {
          self.op_names.entry(op.clone()).or_default().insert(op_name);
        }
      }
      Some(Some((old, _, _))) if old == &op => {
        if let Some(op_name) = op_name {
          self.op_names.entry(op).or_default().insert(op_name);
        }
      }
      Some(_) => {
        self.members.insert(name, None);
      }
    }
  }

  fn get(&self, name: &str) -> Option<&str> {
    self
      .members
      .get(name)
      .and_then(|v| v.as_ref().map(|(op, _, _)| op.as_str()))
  }
}

struct RouteIndex {
  by_method_path: HashMap<(String, String), String>,
}

impl RouteIndex {
  fn from_seed(nodes: &[Node]) -> Self {
    let mut by_method_path = HashMap::new();
    for node in nodes {
      if node.kind != "route" {
        continue;
      }
      if let Some((method, path)) = parse_route_id(&node.id) {
        by_method_path.insert((method, path), node.id.clone());
      }
    }
    Self { by_method_path }
  }

  fn get(&self, method: &str, path: &str) -> Option<&String> {
    self
      .by_method_path
      .get(&(method.to_owned(), path.to_owned()))
  }
}

struct GqlIndex {
  by_id: HashSet<String>,
  by_name: HashMap<String, Vec<String>>,
}

impl GqlIndex {
  fn from_seed(nodes: &[Node]) -> Self {
    let mut by_id = HashSet::new();
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for node in nodes {
      if node.kind != "gql" {
        continue;
      }
      by_id.insert(node.id.clone());
      let mut names = Vec::new();
      if let Some(name) = node.name.clone() {
        names.push(name);
      }
      if let Some(rest) = node.id.strip_prefix("gql:") {
        names.push(rest.to_owned());
      }
      for name in names {
        let entry = by_name.entry(name).or_default();
        if !entry.contains(&node.id) {
          entry.push(node.id.clone());
        }
      }
    }
    Self { by_id, by_name }
  }

  fn add_nodes(&mut self, nodes: &[Node]) {
    for node in nodes {
      if node.kind != "gql" {
        continue;
      }
      self.by_id.insert(node.id.clone());
      let mut names = Vec::new();
      if let Some(name) = node.name.clone() {
        names.push(name);
      }
      if let Some(rest) = node.id.strip_prefix("gql:") {
        names.push(rest.to_owned());
      }
      for name in names {
        let entry = self.by_name.entry(name).or_default();
        if !entry.contains(&node.id) {
          entry.push(node.id.clone());
        }
      }
    }
  }

  fn resolve(&self, literal: &str) -> Option<String> {
    if self.by_id.contains(literal) {
      return Some(literal.to_owned());
    }
    if let Some(id) = literal.strip_prefix("gql:") {
      if self.by_id.contains(&format!("gql:{id}")) {
        return Some(format!("gql:{id}"));
      }
    }
    let matches = self.by_name.get(literal)?;
    if matches.len() == 1 {
      Some(matches[0].clone())
    } else {
      None
    }
  }
}

fn parse_route_id(id: &str) -> Option<(String, String)> {
  let rest = id.strip_prefix("route:")?;
  let (method, path) = rest.split_once(' ')?;
  Some((method.to_owned(), path.to_owned()))
}

fn node_short_name(node: &Node) -> Option<String> {
  if let Some(name) = node.name.clone() {
    if let Some((_, method)) = name.rsplit_once('.') {
      return Some(method.to_owned());
    }
    return Some(name);
  }
  let id = node.id.as_str();
  let after = id.rsplit('#').next()?;
  if let Some((_, method)) = after.rsplit_once('.') {
    Some(method.to_owned())
  } else {
    Some(after.to_owned())
  }
}

fn name_to_http_targets(nodes: &[Node], edges: &[Edge]) -> HashMap<String, Vec<String>> {
  let mut id_to_dsts: HashMap<String, Vec<String>> = HashMap::new();
  for edge in edges {
    if edge.kind != "CALLS" {
      continue;
    }
    if !(edge.dst.starts_with("route:") || edge.dst.starts_with("gql:")) {
      continue;
    }
    let entry = id_to_dsts.entry(edge.src.clone()).or_default();
    if !entry.contains(&edge.dst) {
      entry.push(edge.dst.clone());
    }
  }
  let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
  for node in nodes {
    if !matches!(node.kind.as_str(), "fn" | "hook" | "component") {
      continue;
    }
    let Some(name) = node_short_name(node) else {
      continue;
    };
    by_name.entry(name).or_default().push(node.id.clone());
  }
  let mut targets = HashMap::new();
  for (name, ids) in by_name {
    let sets: Vec<&Vec<String>> = ids.iter().filter_map(|id| id_to_dsts.get(id)).collect();
    if sets.is_empty() {
      continue;
    }
    let first = sets[0];
    if sets.iter().all(|s| *s == first) {
      targets.insert(name, first.clone());
    }
  }
  targets
}

fn collect_propagated_calls(
  node: TsNode,
  source: &str,
  file_path: &str,
  seed_ids: &HashSet<String>,
  targets: &HashMap<String, Vec<String>>,
  edges: &mut Vec<Edge>,
) -> usize {
  let mut added = 0;
  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if let Some(name) = callee_identifier(function, source) {
        if let Some(dsts) = targets.get(&name) {
          if let Some(src) = enclosing_caller_id(node, source, file_path, seed_ids) {
            for dst in dsts {
              if src == *dst {
                continue;
              }
              let before = edges.len();
              push_edge(
                edges,
                Edge::new(src.clone(), dst.clone(), "CALLS", CONFIDENCE_PROPAGATED)
                  .observed(file_path, line_number(node.start_position().row)),
              );
              if edges.len() > before {
                added += 1;
              }
            }
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    added += collect_propagated_calls(
      node.named_child(i).unwrap(),
      source,
      file_path,
      seed_ids,
      targets,
      edges,
    );
  }
  added
}

fn callee_identifier(function: TsNode, source: &str) -> Option<String> {
  match function.kind() {
    "identifier" => Some(node_text(function, source)).filter(|s| !s.is_empty()),
    // Apollo Codegen emits `ApolloReactHooks.useMutation(Document)`; the
    // namespace-qualified call is still a GraphQL document use.
    "member_expression" => function
      .child_by_field_name("property")
      .map(|n| node_text(n, source))
      .filter(|s| !s.is_empty()),
    "instantiation_expression" => function
      .named_child(0)
      .filter(|n| n.kind() == "identifier")
      .map(|n| node_text(n, source))
      .filter(|s| !s.is_empty()),
    _ => None,
  }
}

fn parse_gql_call(
  node: TsNode,
  source: &str,
  file_root: TsNode,
  documents: &DocumentSymbols,
) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  let name = callee_identifier(function, source)?;
  if GQL_TAGS.contains(&name.as_str()) {
    if let Some(lit) = gql_template_from_call(node, source) {
      return parse_gql_op_id(&lit);
    }
  }
  if GQL_HOOKS.contains(&name.as_str()) || name == "graphql" {
    let first = node.child_by_field_name("arguments")?.named_child(0)?;
    return gql_from_arg(first, source, file_root, documents);
  }
  None
}

fn gql_from_arg(
  node: TsNode,
  source: &str,
  file_root: TsNode,
  documents: &DocumentSymbols,
) -> Option<String> {
  if node.kind() == "call_expression" {
    return parse_gql_call(node, source, file_root, documents);
  }
  if let Some(lit) =
    gql_template_from_call(node, source).or_else(|| string_literal_text(node, source))
  {
    if let Some(op) = parse_gql_op_id(&lit) {
      return Some(op);
    }
  }
  if node.kind() == "identifier" {
    let name = node_text(node, source);
    if let Some(op) = lookup_same_file_gql(file_root, source, &name) {
      return Some(op);
    }
    return documents.get(&name).map(str::to_owned);
  }
  None
}

fn gql_template_from_call(node: TsNode, source: &str) -> Option<String> {
  if let Some(args) = node.child_by_field_name("arguments") {
    if let Some(first) = args.named_child(0) {
      if let Some(lit) = string_literal_text(first, source) {
        return Some(lit);
      }
    }
  }
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "template_string" {
      return string_literal_text(child, source);
    }
  }
  None
}

fn lookup_same_file_gql(node: TsNode, source: &str, name: &str) -> Option<String> {
  if node.kind() == "variable_declarator" {
    if let Some(binding) = node.child_by_field_name("name") {
      if binding.kind() == "identifier" && node_text(binding, source) == name {
        if let Some(value) = node.child_by_field_name("value") {
          if let Some((op, _)) = gql_from_value(value, source) {
            return Some(op);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(op) = lookup_same_file_gql(node.named_child(i).unwrap(), source, name) {
      return Some(op);
    }
  }
  None
}

fn gql_from_value(node: TsNode, source: &str) -> Option<(String, Option<String>)> {
  if node.kind() == "call_expression" {
    let function = node.child_by_field_name("function")?;
    let name = callee_identifier(function, source)?;
    if GQL_TAGS.contains(&name.as_str()) {
      let lit = gql_template_from_call(node, source)?;
      return parse_gql_op(&lit);
    }
  }
  if let Some(lit) = string_literal_text(node, source) {
    return parse_gql_op(&lit);
  }
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() == "template_string" {
      if let Some(lit) = string_literal_text(child, source) {
        return parse_gql_op(&lit);
      }
    }
  }
  None
}

const GQL_OPS: &[(&str, &str)] = &[
  ("subscription", "Subscription"),
  ("mutation", "Mutation"),
  ("query", "Query"),
];

/// Words that introduce a type name. `type Query` is not the operation keyword `query`.
const GQL_NAME_CONTEXT: &[&str] = &[
  "type",
  "interface",
  "enum",
  "input",
  "union",
  "scalar",
  "schema",
  "extend",
  "implements",
  "on",
  "fragment",
];

fn parse_gql_op_id(text: &str) -> Option<String> {
  parse_gql_op(text).map(|(id, _)| id)
}

/// `(Type.rootField, operationName)`. The id stays the contract between client
/// and server; the name is what the caller wrote (`mutation MakeOrder`).
fn parse_gql_op(text: &str) -> Option<(String, Option<String>)> {
  let (ty, after) = find_gql_operation(text)?;
  let body = selection_set_body(after)?;
  let field = first_gql_field(body)?;
  Some((format!("{ty}.{field}"), gql_operation_name(after)))
}

/// The selected root field, ignoring a client-side alias:
/// `result: project { … }` → `project`, `...on X` → `None`.
///
/// The `gql:` id is the client↔server contract (the server schema and the
/// codegen both use the real field), so the alias must not become part of it.
fn first_gql_field(s: &str) -> Option<&str> {
  let rest = skip_gql_noise(s);
  if rest.starts_with("...") {
    return None;
  }
  let first = first_gql_ident(rest)?;
  let after = skip_gql_noise(&rest[first.len()..]);
  let Some(after_colon) = after.strip_prefix(':') else {
    return Some(first);
  };
  first_gql_ident(skip_gql_noise(after_colon))
}

/// The identifier between the operation keyword and its arguments/selection:
/// `query AccountGet($id: ID!)` → `AccountGet`, `query { … }` → `None`.
fn gql_operation_name(after: &str) -> Option<String> {
  let mut i = 0;
  while i < after.len() {
    let rest = &after[i..];
    let c = rest.chars().next()?;
    if c.is_whitespace() || c == ',' {
      i += c.len_utf8();
      continue;
    }
    if c == '#' {
      i = skip_gql_line(after, i);
      continue;
    }
    if c == '{' || c == '(' {
      return None;
    }
    if c == '_' || c.is_ascii_alphanumeric() {
      let start = i;
      let end = skip_gql_ident(after, i);
      let name = &after[start..end];
      let mut j = end;
      while j < after.len() {
        let next = after[j..].chars().next()?;
        if next.is_whitespace() || next == ',' {
          j += next.len_utf8();
          continue;
        }
        if next == '(' || next == '{' {
          return Some(name.to_owned());
        }
        return None;
      }
      return None;
    }
    return None;
  }
  None
}

fn find_gql_operation(text: &str) -> Option<(&'static str, &str)> {
  let mut i = 0;
  let mut prev = "";
  while i < text.len() {
    let rest = &text[i..];
    let c = rest.chars().next()?;
    if c.is_whitespace() || c == ',' {
      i += c.len_utf8();
      continue;
    }
    if c == '#' {
      i = skip_gql_line(text, i);
      continue;
    }
    if rest.starts_with("\"\"\"") {
      i = skip_gql_block_string(text, i);
      prev = "";
      continue;
    }
    if c == '"' || c == '\'' {
      i = skip_gql_string(text, i, c);
      prev = "";
      continue;
    }
    if let Some((ty, len)) = gql_op_at(rest) {
      if !gql_name_context(prev) {
        return Some((ty, &text[i + len..]));
      }
    }
    if c == '_' || c.is_ascii_alphanumeric() {
      let start = i;
      i = skip_gql_ident(text, i);
      prev = &text[start..i];
      continue;
    }
    prev = "";
    i += c.len_utf8();
  }
  None
}

fn gql_name_context(prev: &str) -> bool {
  GQL_NAME_CONTEXT
    .iter()
    .any(|kw| prev.eq_ignore_ascii_case(kw))
}

fn gql_op_at(s: &str) -> Option<(&'static str, usize)> {
  for (kw, ty) in GQL_OPS {
    let Some(prefix) = s.get(..kw.len()) else {
      continue;
    };
    if !prefix.eq_ignore_ascii_case(kw) {
      continue;
    }
    let boundary = s[kw.len()..]
      .chars()
      .next()
      .map(|c| !(c.is_ascii_alphanumeric() || c == '_'))
      .unwrap_or(true);
    if boundary {
      return Some((*ty, kw.len()));
    }
  }
  None
}

fn selection_set_body(text: &str) -> Option<&str> {
  let mut i = 0;
  while i < text.len() {
    let rest = &text[i..];
    let c = rest.chars().next()?;
    if c.is_whitespace() || c == ',' {
      i += c.len_utf8();
      continue;
    }
    if c == '#' {
      i = skip_gql_line(text, i);
      continue;
    }
    if rest.starts_with("\"\"\"") {
      i = skip_gql_block_string(text, i);
      continue;
    }
    if c == '"' || c == '\'' {
      i = skip_gql_string(text, i, c);
      continue;
    }
    if c == '{' {
      return Some(&text[i + 1..]);
    }
    i += c.len_utf8();
  }
  None
}

fn skip_gql_noise(text: &str) -> &str {
  let mut i = 0;
  while i < text.len() {
    let rest = &text[i..];
    let c = rest.chars().next().unwrap();
    if c.is_whitespace() || c == ',' {
      i += c.len_utf8();
      continue;
    }
    if c == '#' {
      i = skip_gql_line(text, i);
      continue;
    }
    break;
  }
  &text[i..]
}

fn skip_gql_ident(text: &str, start: usize) -> usize {
  let mut i = start;
  while let Some(c) = text[i..].chars().next() {
    if c == '_' || c.is_ascii_alphanumeric() {
      i += c.len_utf8();
    } else {
      break;
    }
  }
  i
}

fn skip_gql_line(text: &str, i: usize) -> usize {
  text[i..]
    .find('\n')
    .map(|rel| i + rel + 1)
    .unwrap_or(text.len())
}

fn skip_gql_string(text: &str, i: usize, quote: char) -> usize {
  let mut chars = text[i..].chars();
  let mut consumed = chars.next().map(|c| c.len_utf8()).unwrap_or(0);
  while let Some(c) = chars.next() {
    consumed += c.len_utf8();
    if c == '\\' {
      if let Some(n) = chars.next() {
        consumed += n.len_utf8();
      }
      continue;
    }
    if c == quote {
      break;
    }
  }
  i + consumed
}

fn skip_gql_block_string(text: &str, i: usize) -> usize {
  let rest = text.get(i + 3..).unwrap_or("");
  rest
    .find("\"\"\"")
    .map(|rel| i + 3 + rel + 3)
    .unwrap_or(text.len())
}

fn first_gql_ident(s: &str) -> Option<&str> {
  let s = s.trim_start();
  if s.starts_with("...") {
    return None;
  }
  let mut end = 0;
  for (i, ch) in s.char_indices() {
    let ok = if i == 0 {
      ch.is_ascii_alphabetic() || ch == '_'
    } else {
      ch.is_ascii_alphanumeric() || ch == '_'
    };
    if !ok {
      break;
    }
    end = i + ch.len_utf8();
  }
  if end == 0 {
    None
  } else {
    Some(&s[..end])
  }
}

fn collect_document_symbols(
  node: TsNode,
  source: &str,
  file_path: &str,
  symbols: &mut DocumentSymbols,
) {
  if node.kind() == "variable_declarator" && is_export_const(node) {
    if let Some(binding) = node.child_by_field_name("name") {
      if binding.kind() == "identifier" {
        let name = node_text(binding, source);
        if let Some(value) = node.child_by_field_name("value") {
          if let Some((op, op_name)) = gql_from_value(value, source) {
            symbols.insert_op(
              name,
              op,
              op_name,
              file_path.to_owned(),
              Some(line_number(value.start_position().row)),
            );
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_document_symbols(node.named_child(i).unwrap(), source, file_path, symbols);
  }
}

fn collect_graphql_file_bindings(
  node: TsNode,
  source: &str,
  file_path: &str,
  graphql_ops: &HashMap<String, Option<(String, Option<String>)>>,
  symbols: &mut DocumentSymbols,
) {
  match node.kind() {
    "import_statement" | "export_statement" => {
      bind_graphql_module(node, source, file_path, graphql_ops, symbols);
    }
    _ => {}
  }
  for i in 0..node.named_child_count() {
    collect_graphql_file_bindings(
      node.named_child(i).unwrap(),
      source,
      file_path,
      graphql_ops,
      symbols,
    );
  }
}

fn bind_graphql_module(
  node: TsNode,
  source: &str,
  file_path: &str,
  graphql_ops: &HashMap<String, Option<(String, Option<String>)>>,
  symbols: &mut DocumentSymbols,
) {
  let Some(source_node) = node.child_by_field_name("source") else {
    return;
  };
  let Some(spec) = string_literal_text(source_node, source) else {
    return;
  };
  if !(spec.ends_with(".graphql") || spec.ends_with(".gql")) {
    return;
  }
  let Some(resolved) = resolve_relative(file_path, &spec) else {
    return;
  };
  let Some(Some((op, op_name))) = graphql_ops.get(&resolved) else {
    return;
  };
  for name in graphql_binding_names_entry(node, source) {
    symbols.insert_op(name, op.clone(), op_name.clone(), resolved.clone(), None);
  }
}

fn graphql_binding_names(node: TsNode, source: &str, names: &mut Vec<String>) {
  if node.kind() == "import_statement" {
    for i in 0..node.named_child_count() {
      let child = node.named_child(i).unwrap();
      if child.kind() == "string" {
        continue;
      }
      collect_import_binding_names(child, source, names);
    }
    return;
  }
  walk_export_specifiers(node, source, names);
}

fn graphql_binding_names_entry(node: TsNode, source: &str) -> Vec<String> {
  let mut names = Vec::new();
  graphql_binding_names(node, source, &mut names);
  names
}

fn collect_import_binding_names(node: TsNode, source: &str, names: &mut Vec<String>) {
  match node.kind() {
    "identifier" => {
      let text = node_text(node, source);
      if !text.is_empty() {
        names.push(text);
      }
    }
    "import_clause" | "named_imports" | "namespace_import" => {
      for i in 0..node.named_child_count() {
        collect_import_binding_names(node.named_child(i).unwrap(), source, names);
      }
    }
    "import_specifier" => {
      let name_node = node
        .child_by_field_name("alias")
        .or_else(|| node.child_by_field_name("name"))
        .or_else(|| node.named_child(0));
      if let Some(n) = name_node {
        if n.kind() == "identifier" {
          let text = node_text(n, source);
          if !text.is_empty() && text != "default" {
            names.push(text);
          }
        }
      }
    }
    _ => {
      for i in 0..node.named_child_count() {
        collect_import_binding_names(node.named_child(i).unwrap(), source, names);
      }
    }
  }
}

fn walk_export_specifiers(node: TsNode, source: &str, names: &mut Vec<String>) {
  if node.kind() == "export_specifier" {
    let alias = node.child_by_field_name("alias");
    let name = node.child_by_field_name("name");
    if let Some(alias) = alias {
      let text = node_text(alias, source);
      if !text.is_empty() {
        names.push(text);
      }
      return;
    }
    if let Some(name) = name {
      let text = node_text(name, source);
      if !text.is_empty() && text != "default" {
        names.push(text);
      }
    }
    return;
  }
  for i in 0..node.named_child_count() {
    walk_export_specifiers(node.named_child(i).unwrap(), source, names);
  }
}

fn resolve_relative(from_file: &str, spec: &str) -> Option<String> {
  if !spec.starts_with('.') {
    return None;
  }
  let parent = from_file.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
  let mut parts: Vec<&str> = parent.split('/').filter(|s| !s.is_empty()).collect();
  for seg in spec.split('/') {
    match seg {
      "." => {}
      ".." => {
        parts.pop();
      }
      s => parts.push(s),
    }
  }
  Some(parts.join("/"))
}

fn is_export_const(declarator: TsNode) -> bool {
  let Some(decl) = declarator.parent() else {
    return false;
  };
  if !matches!(decl.kind(), "lexical_declaration" | "variable_declaration") {
    return false;
  }
  let Some(parent) = decl.parent() else {
    return false;
  };
  parent.kind() == "export_statement"
}

fn seed_gql_from_documents(
  documents: &DocumentSymbols,
  seed_ids: &HashSet<String>,
) -> (Vec<Node>, Vec<Edge>) {
  let mut nodes = Vec::new();
  let mut edges = Vec::new();
  let mut seen = HashSet::new();
  for entry in documents.members.values() {
    let Some((op, path, line)) = entry else {
      continue;
    };
    let id = format!("gql:{op}");
    if seed_ids.contains(&id) || !seen.insert(id.clone()) {
      continue;
    }
    let names = documents.op_names.get(op);
    // The id stays `Type.field` (the FE↔BE contract) while the name is what
    // the caller wrote, so `find MakeOrder` reaches the operation.
    let display = names
      .and_then(|names| names.iter().next().cloned())
      .unwrap_or_else(|| op.clone());
    nodes.push(Node {
      id: id.clone(),
      kind: "gql".to_owned(),
      name: Some(display),
      path: Some(path.clone()),
      line: *line,
    });
    // Two documents with the same root field collapse into one contract node.
    // Give every operation name its own addressable node so `find
    // DataLabProjects` explains which document it is.
    if let Some(names) = names.filter(|names| names.len() > 1) {
      for name in names {
        let alias = format!("gql_op:{name}");
        if !seen.insert(alias.clone()) {
          continue;
        }
        nodes.push(Node {
          id: alias.clone(),
          kind: "gql_op".to_owned(),
          name: Some(name.clone()),
          path: Some(path.clone()),
          line: *line,
        });
        edges.push(
          Edge::new(alias, id.clone(), "ALIASES", 0.9).observed(path, line.unwrap_or_default()),
        );
      }
    }
  }
  (nodes, edges)
}

#[allow(clippy::too_many_arguments)]
fn collect_calls(
  node: TsNode,
  source: &str,
  file_path: &str,
  file_root: TsNode,
  seed_ids: &HashSet<String>,
  routes: &RouteIndex,
  gql: &GqlIndex,
  documents: &DocumentSymbols,
  nodes: &mut Vec<Node>,
  http_calls: &mut HashSet<String>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some(src) = enclosing_caller_id(node, source, file_path, seed_ids) {
      if let Some(call) = parse_http_call(node, source) {
        let evidence_line = call_evidence_line(node, source);
        if let Some(dst) = resolve_target(&call, routes, gql) {
          push_edge(
            edges,
            Edge::new(src.clone(), dst, "CALLS", CONFIDENCE).observed(file_path, evidence_line),
          );
        } else if let Some(id) = unresolved_http_call_id(&call) {
          // Unresolved literal client call: a stable cross-repo counterpart for
          // a server route in another graph. Resolved calls keep the old edge
          // only (no twin node), so existing graphs and goldens do not change.
          if http_calls.insert(id.clone()) {
            let (method, path) = id
              .strip_prefix("http_call:")
              .and_then(|rest| rest.split_once(' '))
              .unwrap_or(("GET", ""));
            nodes.push(Node {
              id: id.clone(),
              kind: "http_call".to_owned(),
              name: Some(format!("{method} {path}")),
              path: Some(file_path.to_owned()),
              line: Some(evidence_line),
            });
          }
          let confidence = if call.method_defaulted {
            CONFIDENCE_DEFAULTED
          } else {
            CONFIDENCE
          };
          push_edge(
            edges,
            Edge::new(src.clone(), id, "CALLS", confidence).observed(file_path, evidence_line),
          );
        }
      }
      if let Some(op) = parse_gql_call(node, source, file_root, documents) {
        if let Some(dst) = gql.resolve(&op) {
          push_edge(
            edges,
            Edge::new(src, dst, "CALLS", CONFIDENCE)
              .observed(file_path, call_evidence_line(node, source)),
          );
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_calls(
      node.named_child(i).unwrap(),
      source,
      file_path,
      file_root,
      seed_ids,
      routes,
      gql,
      documents,
      nodes,
      http_calls,
      edges,
    );
  }
}

struct HttpCall {
  method: String,
  literal: String,
  method_defaulted: bool,
}

fn parse_http_call(node: TsNode, source: &str) -> Option<HttpCall> {
  let function = node.child_by_field_name("function")?;
  let args = node.child_by_field_name("arguments")?;
  let first = args.named_child(0)?;

  if first.kind() == "object" {
    return object_url_call(function, first, source);
  }

  let literal = string_literal_text(first, source)?;

  if function.kind() == "identifier" && node_text(function, source) == "fetch" {
    let method = args
      .named_child(1)
      .and_then(|second| object_method(second, source));
    let method_defaulted = method.is_none();
    let method = method.unwrap_or_else(|| "GET".to_owned());
    return Some(HttpCall {
      method,
      literal,
      method_defaulted,
    });
  }

  if function.kind() == "member_expression" {
    let object = function.child_by_field_name("object")?;
    let property = function.child_by_field_name("property")?;
    if object.kind() != "identifier" || node_text(object, source) != "axios" {
      return None;
    }
    let prop = node_text(property, source);
    let method = AXIOS_METHODS
      .iter()
      .find(|(name, _)| *name == prop)
      .map(|(_, method)| (*method).to_owned())?;
    return Some(HttpCall {
      method,
      literal,
      method_defaulted: false,
    });
  }

  None
}

fn object_url_call(function: TsNode, obj: TsNode, source: &str) -> Option<HttpCall> {
  if !is_identifier_callee(function) {
    return None;
  }
  let literal = object_prop_literal(obj, source, "url")?;
  let method = object_method(obj, source);
  let method_defaulted = method.is_none();
  Some(HttpCall {
    method: method.unwrap_or_else(|| "GET".to_owned()),
    literal,
    method_defaulted,
  })
}

fn is_identifier_callee(function: TsNode) -> bool {
  match function.kind() {
    "identifier" => true,
    "instantiation_expression" => function
      .named_child(0)
      .is_some_and(|n| n.kind() == "identifier"),
    _ => false,
  }
}

fn resolve_target(call: &HttpCall, routes: &RouteIndex, gql: &GqlIndex) -> Option<String> {
  if let Some(path) = path_from_url(&call.literal) {
    return routes.get(&call.method, &path).cloned();
  }
  gql.resolve(&call.literal)
}

/// `http_call:METHOD path` for an unresolved literal, or `None` for dynamic /
/// non-URL literals (those stay unlinked instead of inventing a node).
fn unresolved_http_call_id(call: &HttpCall) -> Option<String> {
  let path = path_from_url(&call.literal)?;
  let path = normalize_http_path(&path);
  Some(format!("http_call:{} {}", call.method, path))
}

/// Drop query/hash, collapse `//`, remove a trailing `/` (except the root).
fn normalize_http_path(path: &str) -> String {
  let mut path = path
    .split('?')
    .next()
    .unwrap_or(path)
    .split('#')
    .next()
    .unwrap_or(path)
    .replace('\\', "/");
  while path.contains("//") {
    path = path.replace("//", "/");
  }
  if path.len() > 1 && path.ends_with('/') {
    path.pop();
  }
  if path.is_empty() {
    "/".to_owned()
  } else if path.starts_with('/') {
    path
  } else {
    format!("/{path}")
  }
}

fn path_from_url(raw: &str) -> Option<String> {
  let without_query = raw.split('?').next().unwrap_or(raw);
  if without_query.starts_with('/') {
    return Some(without_query.to_owned());
  }
  let rest = without_query
    .strip_prefix("https://")
    .or_else(|| without_query.strip_prefix("http://"))?;
  let slash = rest.find('/')?;
  Some(rest[slash..].to_owned())
}

fn object_method(node: TsNode, source: &str) -> Option<String> {
  object_prop_literal(node, source, "method").map(|s| s.to_ascii_uppercase())
}

fn call_evidence_line(node: TsNode, source: &str) -> u32 {
  if let Some(args) = node.child_by_field_name("arguments") {
    if let Some(first) = args.named_child(0) {
      if first.kind() == "object" {
        if let Some(value) = object_prop_value(first, source, "url") {
          return line_number(value.start_position().row);
        }
      }
      return line_number(first.start_position().row);
    }
  }
  line_number(node.start_position().row)
}

fn object_prop_value<'a>(node: TsNode<'a>, source: &str, key_name: &str) -> Option<TsNode<'a>> {
  if node.kind() != "object" {
    return None;
  }
  for i in 0..node.named_child_count() {
    let pair = node.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let key = pair.child_by_field_name("key")?;
    let key_text = node_text(key, source);
    let key_text = key_text.trim_matches(|c| c == '"' || c == '\'');
    if key_text != key_name {
      continue;
    }
    return pair.child_by_field_name("value");
  }
  None
}

fn object_prop_literal(node: TsNode, source: &str, key_name: &str) -> Option<String> {
  if node.kind() != "object" {
    return None;
  }
  for i in 0..node.named_child_count() {
    let pair = node.named_child(i).unwrap();
    if pair.kind() != "pair" {
      continue;
    }
    let key = pair.child_by_field_name("key")?;
    let key_text = node_text(key, source);
    let key_text = key_text.trim_matches(|c| c == '"' || c == '\'');
    if key_text != key_name {
      continue;
    }
    let value = pair.child_by_field_name("value")?;
    return string_literal_text(value, source);
  }
  None
}

fn enclosing_caller_id(
  mut node: TsNode,
  source: &str,
  file_path: &str,
  seed_ids: &HashSet<String>,
) -> Option<String> {
  while let Some(parent) = node.parent() {
    node = parent;
    match node.kind() {
      "function_declaration" | "generator_function_declaration" => {
        if let Some(name) = field_name(node, source, "name") {
          if let Some(id) = pick_caller(file_path, &name, seed_ids) {
            return Some(id);
          }
        }
      }
      "method_definition" => {
        let method_name = field_name(node, source, "name")?;
        if method_name == "constructor" {
          continue;
        }
        if let Some(class_node) = node
          .parent()
          .and_then(|p| p.parent())
          .filter(|p| p.kind() == "class_declaration")
        {
          if let Some(class_name) = field_name(class_node, source, "name") {
            let name = format!("{class_name}.{method_name}");
            if let Some(id) = pick_caller(file_path, &name, seed_ids) {
              return Some(id);
            }
          }
        }
        if let Some(id) = pick_caller(file_path, &method_name, seed_ids) {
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
        if !is_function_like(value) {
          continue;
        }
        let name = node_text(name_node, source);
        if let Some(id) = pick_caller(file_path, &name, seed_ids) {
          return Some(id);
        }
      }
      _ => {}
    }
  }
  None
}

fn pick_caller(file_path: &str, name: &str, seed_ids: &HashSet<String>) -> Option<String> {
  let component = format!("component:{file_path}#{name}");
  if seed_ids.contains(&component) {
    return Some(component);
  }
  let hook = format!("hook:{file_path}#{name}");
  if seed_ids.contains(&hook) {
    return Some(hook);
  }
  let function = fn_id(file_path, name);
  if seed_ids.contains(&function) {
    return Some(function);
  }
  None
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

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "string" => Some(unquote(&node_text(node, source))),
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
  Some(unquote(&node_text(node, source)))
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

fn push_edge(edges: &mut Vec<Edge>, edge: Edge) {
  if !edges
    .iter()
    .any(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
  {
    edges.push(edge);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;
  use std::sync::atomic::{AtomicU64, Ordering};

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-http-client-{}-{}-{}",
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
    let result = HttpClientExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn seed_node(id: &str, kind: &str, name: &str, path: &str) -> Node {
    Node {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),
      line: None,
    }
  }

  fn calls(result: &ExtractResult, src: &str, dst: &str) -> bool {
    result
      .edges
      .iter()
      .any(|e| e.kind == "CALLS" && e.src == src && e.dst == dst && e.confidence >= 0.6)
  }

  fn route_get_users() -> Node {
    seed_node(
      "route:GET /api/users",
      "route",
      "GET /api/users",
      "src/app.ts",
    )
  }

  fn route_post_users() -> Node {
    seed_node(
      "route:POST /api/users",
      "route",
      "POST /api/users",
      "src/app.ts",
    )
  }

  fn fn_register() -> Node {
    seed_node(
      "fn:src/RegisterForm.ts#RegisterForm",
      "fn",
      "RegisterForm",
      "src/RegisterForm.ts",
    )
  }

  #[test]
  fn unresolved_fetch_creates_http_call_node() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(result
      .nodes
      .iter()
      .any(|node| node.id == "http_call:GET /api/users" && node.kind == "http_call"));
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "http_call:GET /api/users"
    ));
  }

  #[test]
  fn unresolved_fetch_post_method_option_creates_http_call() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users', { method: 'POST' }) }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "http_call:POST /api/users"
    ));
  }

  #[test]
  fn unresolved_axios_post_creates_http_call() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { axios.post('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "http_call:POST /api/users"
    ));
  }

  #[test]
  fn unresolved_api_client_object_creates_http_call() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { apiClient({ url: '/api/x', method: 'PUT' }) }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "http_call:PUT /api/x"
    ));
  }

  #[test]
  fn unresolved_dynamic_url_creates_no_http_call() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm(id) { fetch(`/api/users/${id}`) }\n",
      )],
      &seed,
    );
    assert!(!result.nodes.iter().any(|node| node.kind == "http_call"));
    assert!(result.edges.is_empty());
  }

  #[test]
  fn resolved_route_does_not_create_http_call_twin() {
    let seed = vec![fn_register(), route_get_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(!result.nodes.iter().any(|node| node.kind == "http_call"));
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
  }

  #[test]
  fn fetch_defaults_to_get() {
    let seed = vec![fn_register(), route_get_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
  }

  #[test]
  fn fetch_post_method_option() {
    let seed = vec![fn_register(), route_post_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users', { method: 'POST' }) }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:POST /api/users"
    ));
  }

  #[test]
  fn axios_post() {
    let seed = vec![fn_register(), route_post_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { axios.post('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:POST /api/users"
    ));
  }

  #[test]
  fn api_client_object_url_and_method() {
    let seed = vec![
      seed_node(
        "fn:src/api.ts#getBroadcastsActive",
        "fn",
        "getBroadcastsActive",
        "src/api.ts",
      ),
      seed_node(
        "route:GET /api/broadcasts/active",
        "route",
        "GET /api/broadcasts/active",
        "src/app.ts",
      ),
    ];
    let result = extract_with_seed(
      &[(
        "src/api.ts",
        "export function getBroadcastsActive(params, signal) {\n  return apiClient<Dto>({ url: `/api/broadcasts/active`, method: 'GET', params, signal });\n}\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/api.ts#getBroadcastsActive",
      "route:GET /api/broadcasts/active"
    ));
    assert!(result.edges.iter().any(|e| {
      e.src == "fn:src/api.ts#getBroadcastsActive"
        && e.dst == "route:GET /api/broadcasts/active"
        && e.kind == "CALLS"
        && (e.confidence - CONFIDENCE).abs() < f32::EPSILON
    }));
  }

  #[test]
  fn fetch_static_template_url() {
    let seed = vec![fn_register(), route_get_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch(`/api/users`) }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
  }

  #[test]
  fn skips_template_string() {
    let seed = vec![fn_register(), route_get_users()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm(id) { fetch(`/api/users/${id}`) }\n",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn skips_interpolated_template_in_object_url() {
    let seed = vec![
      fn_register(),
      seed_node(
        "route:GET /api/broadcasts/active",
        "route",
        "GET /api/broadcasts/active",
        "src/app.ts",
      ),
    ];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm(baseUrl, PATH) { apiClient({ url: `${baseUrl}${PATH}`, method: 'GET' }) }\n",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn without_seed_route_reports_unresolved_http_call_not_a_route() {
    let seed = vec![fn_register()];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(!result
      .edges
      .iter()
      .any(|edge| edge.dst.starts_with("route:")));
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "http_call:GET /api/users"
    ));
  }

  #[test]
  fn prefers_component_over_fn() {
    let seed = vec![
      fn_register(),
      seed_node(
        "component:src/RegisterForm.ts#RegisterForm",
        "component",
        "RegisterForm",
        "src/RegisterForm.ts",
      ),
      route_get_users(),
    ];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('/api/users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "component:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
    assert!(!calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "route:GET /api/users"
    ));
  }

  #[test]
  fn gql_literal_query_users() {
    let seed = vec![
      fn_register(),
      seed_node("gql:Query.users", "gql", "Query.users", "schema.graphql"),
    ];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { fetch('Query.users') }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "gql:Query.users"
    ));
  }

  #[test]
  fn orval_hook_and_component_call_route() {
    let seed = vec![
      seed_node(
        "fn:src/api.ts#getBroadcastsActive",
        "fn",
        "getBroadcastsActive",
        "src/api.ts",
      ),
      seed_node(
        "fn:src/api.ts#getGetBroadcastsActiveQueryOptions",
        "fn",
        "getGetBroadcastsActiveQueryOptions",
        "src/api.ts",
      ),
      seed_node(
        "fn:src/api.ts#useGetBroadcastsActive",
        "fn",
        "useGetBroadcastsActive",
        "src/api.ts",
      ),
      seed_node(
        "hook:src/api.ts#useGetBroadcastsActive",
        "hook",
        "useGetBroadcastsActive",
        "src/api.ts",
      ),
      seed_node(
        "component:src/Page.tsx#Page",
        "component",
        "Page",
        "src/Page.tsx",
      ),
      seed_node("fn:src/Page.tsx#Page", "fn", "Page", "src/Page.tsx"),
      seed_node(
        "route:GET /api/broadcasts/active",
        "route",
        "GET /api/broadcasts/active",
        "src/app.ts",
      ),
    ];
    let result = extract_with_seed(
      &[
        (
          "src/api.ts",
          r#"
export function getBroadcastsActive(params, signal) {
  return apiClient({ url: `/api/broadcasts/active`, method: 'GET', params, signal });
}
export function getGetBroadcastsActiveQueryOptions(params) {
  const queryFn = ({ signal }) => getBroadcastsActive(params, signal);
  return { queryFn };
}
export function useGetBroadcastsActive(params) {
  const queryOptions = getGetBroadcastsActiveQueryOptions(params);
  return useQuery(queryOptions);
}
"#,
        ),
        (
          "src/Page.tsx",
          "export function Page() { useGetBroadcastsActive({ id: '1' }); return <div/>; }\n",
        ),
      ],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/api.ts#getBroadcastsActive",
      "route:GET /api/broadcasts/active"
    ));
    assert!(calls(
      &result,
      "hook:src/api.ts#useGetBroadcastsActive",
      "route:GET /api/broadcasts/active"
    ));
    assert!(calls(
      &result,
      "component:src/Page.tsx#Page",
      "route:GET /api/broadcasts/active"
    ));
  }

  #[test]
  fn gql_documents_sharing_root_field_get_operation_aliases() {
    let result = extract_with_seed(
      &[(
        "src/gql/generated.ts",
        r#"
export const ProjectsDocument = gql`
  query DataLabProjects {
    result { id }
  }
`;
export const VmsDocument = gql`
  query DataLabVMs {
    result { id }
  }
`;
"#,
      )],
      &[],
    );
    let ids: Vec<&str> = result.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(ids.contains(&"gql:Query.result"), "{ids:?}");
    assert!(ids.contains(&"gql_op:DataLabProjects"), "{ids:?}");
    assert!(ids.contains(&"gql_op:DataLabVMs"), "{ids:?}");
    assert!(result.edges.iter().any(|edge| {
      edge.kind == "ALIASES"
        && edge.src == "gql_op:DataLabProjects"
        && edge.dst == "gql:Query.result"
    }));
    // A single document keeps one node: the alias would be pure noise.
    let single = extract_with_seed(
      &[(
        "src/gql/one.ts",
        "export const OneDocument = gql`query OnlyOne { result { id } }`;\n",
      )],
      &[],
    );
    assert!(single
      .nodes
      .iter()
      .any(|node| node.id == "gql:Query.result" && node.name.as_deref() == Some("OnlyOne")));
    assert!(!single.nodes.iter().any(|node| node.kind == "gql_op"));
  }

  #[test]
  fn gql_tagged_template_use_query() {
    let seed = vec![
      seed_node(
        "component:src/User.tsx#UserBadge",
        "component",
        "UserBadge",
        "src/User.tsx",
      ),
      seed_node(
        "fn:src/User.tsx#UserBadge",
        "fn",
        "UserBadge",
        "src/User.tsx",
      ),
      seed_node(
        "gql:Query.currentUser",
        "gql",
        "Query.currentUser",
        "schema.graphql",
      ),
    ];
    let result = extract_with_seed(
      &[(
        "src/User.tsx",
        r#"
import { gql, useQuery } from '@apollo/client';
const GET = gql`
  query GetCurrentUser {
    currentUser { id }
  }
`;
export function UserBadge() {
  useQuery(GET);
  return <span/>;
}
"#,
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "component:src/User.tsx#UserBadge",
      "gql:Query.currentUser"
    ));
  }

  #[test]
  fn export_const_gql_without_document_suffix() {
    let seed = vec![
      seed_node("fn:src/login.tsx#Login", "fn", "Login", "src/login.tsx"),
      seed_node(
        "component:src/login.tsx#Login",
        "component",
        "Login",
        "src/login.tsx",
      ),
    ];
    let result = extract_with_seed(
      &[(
        "src/login.tsx",
        r#"
import { gql, useMutation } from '@apollo/client';
export const LOGIN_USER = gql`
  mutation Login($email: String!) {
    login(email: $email) { id }
  }
`;
export function Login() {
  useMutation(LOGIN_USER);
  return <span/>;
}
"#,
      )],
      &seed,
    );
    assert!(result.nodes.iter().any(|n| n.id == "gql:Mutation.login"));
    assert!(calls(
      &result,
      "component:src/login.tsx#Login",
      "gql:Mutation.login"
    ));
  }

  #[test]
  fn apollo_codegen_namespaced_hook_links_document() {
    let seed = vec![seed_node(
      "fn:src/generated.ts#useLoginMutation",
      "fn",
      "useLoginMutation",
      "src/generated.ts",
    )];
    let result = extract_with_seed(
      &[(
        "src/generated.ts",
        r#"
import * as ApolloReactHooks from '@apollo/client';
export const LoginDocument = gql`
  mutation Login($email: String!) {
    login(email: $email) { id }
  }
`;
export function useLoginMutation(baseOptions) {
  return ApolloReactHooks.useMutation(LoginDocument, baseOptions);
}
"#,
      )],
      &seed,
    );
    assert!(
      calls(
        &result,
        "fn:src/generated.ts#useLoginMutation",
        "gql:Mutation.login"
      ),
      "edges={:?}",
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
  }

  #[test]
  fn gql_inline_tagged_template() {
    let seed = vec![
      fn_register(),
      seed_node(
        "gql:Mutation.sendEmail",
        "gql",
        "Mutation.sendEmail",
        "schema.graphql",
      ),
    ];
    let result = extract_with_seed(
      &[(
        "src/RegisterForm.ts",
        "export function RegisterForm() { useMutation(gql`mutation Send { sendEmail { ok } }`) }\n",
      )],
      &seed,
    );
    assert!(calls(
      &result,
      "fn:src/RegisterForm.ts#RegisterForm",
      "gql:Mutation.sendEmail"
    ));
  }

  #[test]
  fn graphql_hoc_and_graphql_file_document() {
    let seed = vec![
      seed_node("fn:src/ops.js#withUsers", "fn", "withUsers", "src/ops.js"),
      seed_node(
        "fn:src/Counter.tsx#ServerCounter",
        "fn",
        "ServerCounter",
        "src/Counter.tsx",
      ),
      seed_node(
        "component:src/Counter.tsx#ServerCounter",
        "component",
        "ServerCounter",
        "src/Counter.tsx",
      ),
      seed_node("gql:Query.users", "gql", "Query.users", "schema.graphql"),
      seed_node(
        "gql:Query.serverCounter",
        "gql",
        "Query.serverCounter",
        "schema.graphql",
      ),
    ];
    let result = extract_with_seed(
      &[
        (
          "src/graphql/UsersQuery.graphql",
          "query Users {\n  users { id }\n}\n",
        ),
        (
          "src/graphql/CounterQuery.graphql",
          "query serverCounterQuery {\n  serverCounter { amount }\n}\n",
        ),
        (
          "src/ops.js",
          "import USERS_QUERY from './graphql/UsersQuery.graphql';\nconst withUsers = (Component) => graphql(USERS_QUERY, {})(Component);\n",
        ),
        (
          "src/docs.ts",
          "export { default as COUNTER_QUERY } from './graphql/CounterQuery.graphql';\n",
        ),
        (
          "src/Counter.tsx",
          "import { useQuery } from '@apollo/react-hooks';\nimport { COUNTER_QUERY } from './docs';\nexport function ServerCounter() {\n  useQuery(COUNTER_QUERY);\n  return null;\n}\n",
        ),
      ],
      &seed,
    );
    assert!(calls(&result, "fn:src/ops.js#withUsers", "gql:Query.users"));
    assert!(calls(
      &result,
      "component:src/Counter.tsx#ServerCounter",
      "gql:Query.serverCounter"
    ));
  }

  #[test]
  fn gql_operation_after_cyrillic_comment() {
    let src = "# Журнал аудита: чтение через GraphQL (B-37), CSV — REST GET /audit-logs/export.\n\nquery AuditLogs(\n$from: String\n) {\n  auditLogs { id }\n}\n";
    assert_eq!(parse_gql_op_id(src).as_deref(), Some("Query.auditLogs"));
  }

  #[test]
  fn gql_keyword_inside_comment_or_type_name_is_not_an_operation() {
    assert_eq!(
      parse_gql_op_id("# query Hidden\ntype Query {\n  users: [User]\n}\n"),
      None
    );
    assert_eq!(
      parse_gql_op_id("# комментарий\nmutation Login {\n  login { id }\n}\n").as_deref(),
      Some("Mutation.login")
    );
  }

  #[test]
  fn gql_alias_resolves_real_root_field() {
    let result = extract_with_seed(
      &[(
        "src/gql/doc.ts",
        "export const ProjectsDocument = gql`\n  query DataLabProjects {\n    result: project { id }\n  }\n`;\n",
      )],
      &[],
    );
    let ids: Vec<&str> = result.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(ids.contains(&"gql:Query.project"), "{ids:?}");
    assert!(!ids.contains(&"gql:Query.result"), "{ids:?}");
  }

  #[test]
  fn gql_alias_in_mutation_with_args() {
    let result = extract_with_seed(
      &[(
        "src/gql/doc.ts",
        "export const LoginDocument = gql`\n  mutation Login($email: String!) {\n    res: login(email: $email) { id }\n  }\n`;\n",
      )],
      &[],
    );
    let ids: Vec<&str> = result.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(ids.contains(&"gql:Mutation.login"), "{ids:?}");
    assert!(!ids.contains(&"gql:Mutation.res"), "{ids:?}");
  }

  #[test]
  fn gql_alias_in_graphql_file() {
    let seed = vec![
      seed_node(
        "component:src/Page.tsx#Page",
        "component",
        "Page",
        "src/Page.tsx",
      ),
      seed_node("fn:src/Page.tsx#Page", "fn", "Page", "src/Page.tsx"),
      seed_node(
        "gql:Query.project",
        "gql",
        "Query.project",
        "schema.graphql",
      ),
    ];
    let result = extract_with_seed(
      &[
        (
          "src/graphql/Projects.graphql",
          "query X {\n  channel: project { id }\n}\n",
        ),
        (
          "src/Page.tsx",
          "import { useQuery } from '@apollo/client';\nimport PROJECTS from './graphql/Projects.graphql';\nexport function Page() {\n  useQuery(PROJECTS);\n  return null;\n}\n",
        ),
      ],
      &seed,
    );
    assert!(
      calls(&result, "component:src/Page.tsx#Page", "gql:Query.project"),
      "edges={:?}",
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(!result
      .edges
      .iter()
      .any(|edge| edge.dst == "gql:Query.channel"));
  }

  #[test]
  fn gql_alias_document_links_component() {
    let seed = vec![
      seed_node(
        "component:src/Page.tsx#Page",
        "component",
        "Page",
        "src/Page.tsx",
      ),
      seed_node("fn:src/Page.tsx#Page", "fn", "Page", "src/Page.tsx"),
      seed_node(
        "gql:Query.project",
        "gql",
        "Query.project",
        "schema.graphql",
      ),
    ];
    let result = extract_with_seed(
      &[(
        "src/Page.tsx",
        r#"
import { gql, useQuery } from '@apollo/client';
export const D = gql`query Q { result: project { id } }`;
export function Page() {
  useQuery(D);
  return null;
}
"#,
      )],
      &seed,
    );
    assert!(
      calls(&result, "component:src/Page.tsx#Page", "gql:Query.project"),
      "edges={:?}",
      result
        .edges
        .iter()
        .map(|e| format!("{}-{}->{}", e.src, e.kind, e.dst))
        .collect::<Vec<_>>()
    );
    assert!(!result
      .edges
      .iter()
      .any(|edge| edge.dst == "gql:Query.result"));
  }

  #[test]
  fn gql_alias_splits_documents_by_real_field() {
    // Different aliases for the same real root field keep one contract node:
    // the alias is presentation-only, so the two documents collapse together.
    let shared = extract_with_seed(
      &[(
        "src/gql/generated.ts",
        r#"
export const ProjectsDocument = gql`
  query Q1 {
    rows: project { id }
  }
`;
export const MoreProjectsDocument = gql`
  query Q2 {
    result: project { id }
  }
`;
"#,
      )],
      &[],
    );
    let ids: Vec<&str> = shared.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(ids.contains(&"gql:Query.project"), "{ids:?}");
    assert!(!ids.contains(&"gql:Query.rows"), "{ids:?}");
    assert!(!ids.contains(&"gql:Query.result"), "{ids:?}");
    assert!(ids.contains(&"gql_op:Q1"), "{ids:?}");
    assert!(ids.contains(&"gql_op:Q2"), "{ids:?}");
    assert!(shared.edges.iter().any(|edge| {
      edge.kind == "ALIASES" && edge.src == "gql_op:Q1" && edge.dst == "gql:Query.project"
    }));
    assert!(shared.edges.iter().any(|edge| {
      edge.kind == "ALIASES" && edge.src == "gql_op:Q2" && edge.dst == "gql:Query.project"
    }));

    // Two documents whose real fields differ stay two contracts, even when both
    // use the same alias text.
    let split = extract_with_seed(
      &[(
        "src/gql/generated.ts",
        r#"
export const ProjectsDocument = gql`
  query Q1 {
    result: project { id }
  }
`;
export const AccountsDocument = gql`
  query Q2 {
    result: account { id }
  }
`;
"#,
      )],
      &[],
    );
    let ids: Vec<&str> = split.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(ids.contains(&"gql:Query.project"), "{ids:?}");
    assert!(ids.contains(&"gql:Query.account"), "{ids:?}");
    assert!(!ids.contains(&"gql:Query.result"), "{ids:?}");
  }

  #[test]
  fn graphql_file_with_leading_comment_binds_operation() {
    let seed = vec![seed_node(
      "fn:src/audit.tsx#AuditPage",
      "fn",
      "AuditPage",
      "src/audit.tsx",
    )];
    let result = extract_with_seed(
      &[
        (
          "src/audit-logs.graphql",
          "# Журнал аудита: чтение через GraphQL (B-37), CSV — REST GET /audit-logs/export.\n\nquery AuditLogs($from: String) {\n  auditLogs { id }\n}\n",
        ),
        (
          "src/audit.tsx",
          "import { useQuery } from '@apollo/client';\nimport AUDIT from './audit-logs.graphql';\nexport function AuditPage() {\n  useQuery(AUDIT);\n  return null;\n}\n",
        ),
      ],
      &seed,
    );
    assert!(result.nodes.iter().any(|n| n.id == "gql:Query.auditLogs"));
    assert!(calls(
      &result,
      "fn:src/audit.tsx#AuditPage",
      "gql:Query.auditLogs"
    ));
  }
}
