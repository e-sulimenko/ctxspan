mod ids;
mod parse;

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::topic_id;
use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.80;

#[derive(Debug, Default, Clone, Copy)]
pub struct KafkaExtractor;

impl Extractor for KafkaExtractor {
  fn name(&self) -> &str {
    "kafkajs"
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

    let mut symbols = TopicSymbols::default();
    for (_file_path, source, tree) in &parsed {
      collect_topic_symbols(tree.root_node(), source, &mut symbols);
    }

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_kafka(
        tree.root_node(),
        source,
        file_path,
        &known_fn_ids,
        &symbols,
        &mut nodes,
        &mut edges,
      );
    }

    Ok(ExtractResult { nodes, edges })
  }
}

/// Unique `(Type, member)` string values from `enum` / const objects in the indexed tree.
/// Ambiguous keys (two different literals) stay unresolved — no fake `topic:`.
#[derive(Debug, Default)]
struct TopicSymbols {
  members: std::collections::HashMap<(String, String), Option<String>>,
}

impl TopicSymbols {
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

fn collect_topic_symbols(node: TsNode, source: &str, symbols: &mut TopicSymbols) {
  match node.kind() {
    "enum_declaration" => collect_enum_members(node, source, symbols),
    "variable_declarator" => collect_const_object_members(node, source, symbols),
    _ => {}
  }
  for i in 0..node.named_child_count() {
    collect_topic_symbols(node.named_child(i).unwrap(), source, symbols);
  }
}

fn collect_enum_members(node: TsNode, source: &str, symbols: &mut TopicSymbols) {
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

fn collect_const_object_members(node: TsNode, source: &str, symbols: &mut TopicSymbols) {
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

fn collect_kafka(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  symbols: &TopicSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    if let Some((topics, edge_kind)) = kafka_access(node, source, symbols) {
      if let Some(caller_id) = enclosing_fn_id(node, source, file_path, known_fn_ids) {
        for (topic, line) in topics {
          let id = topic_id(&topic);
          push_topic_node(nodes, &topic, file_path, line);
          push_edge(edges, &caller_id, &id, edge_kind, file_path, line);
        }
      }
    }
  }

  if node.kind() == "class_declaration" {
    collect_class_event_patterns(node, source, file_path, known_fn_ids, symbols, nodes, edges);
  }

  for i in 0..node.named_child_count() {
    collect_kafka(
      node.named_child(i).unwrap(),
      source,
      file_path,
      known_fn_ids,
      symbols,
      nodes,
      edges,
    );
  }
}

fn kafka_access(
  node: TsNode,
  source: &str,
  symbols: &TopicSymbols,
) -> Option<(Vec<(String, u32)>, &'static str)> {
  let method = callee_method(node, source)?;
  match method.as_str() {
    "send" => {
      let object = first_object_arg(node)?;
      let topic = object_prop_topic(object, source, symbols)?;
      Some((vec![topic], "PUBLISHES"))
    }
    "subscribe" => {
      let object = first_object_arg(node)?;
      let mut topics = Vec::new();
      if let Some(topic) = object_prop_topic(object, source, symbols) {
        topics.push(topic);
      }
      if let Some(list) = object_prop_string_array(object, source, "topics") {
        topics.extend(list);
      }
      if topics.is_empty() {
        None
      } else {
        Some((topics, "CONSUMES"))
      }
    }
    "emit" => {
      if !callee_object_looks_like_kafka(node, source) {
        return None;
      }
      let topic = first_topic_arg(node, source, symbols)?;
      Some((vec![topic], "PUBLISHES"))
    }
    _ => None,
  }
}

fn callee_object_looks_like_kafka(node: TsNode, source: &str) -> bool {
  let Some(function) = node.child_by_field_name("function") else {
    return false;
  };
  if function.kind() != "member_expression" {
    return false;
  }
  let Some(object) = function.child_by_field_name("object") else {
    return false;
  };
  node_text(object, source)
    .to_ascii_lowercase()
    .contains("kafka")
}

fn first_topic_arg(node: TsNode, source: &str, symbols: &TopicSymbols) -> Option<(String, u32)> {
  let args = node.child_by_field_name("arguments")?;
  topic_site(args.named_child(0)?, source, symbols)
}

fn topic_site(node: TsNode, source: &str, symbols: &TopicSymbols) -> Option<(String, u32)> {
  let site = unwrap_ts_value(node);
  let topic = resolve_topic(site, source, symbols)?;
  Some((topic, line_number(site.start_position().row)))
}

fn resolve_topic(node: TsNode, source: &str, symbols: &TopicSymbols) -> Option<String> {
  let node = unwrap_ts_value(node);
  if let Some(literal) = string_literal_text(node, source) {
    return Some(literal);
  }
  if node.kind() != "member_expression" {
    return None;
  }
  let object = node.child_by_field_name("object")?;
  let property = node.child_by_field_name("property")?;
  if object.kind() != "identifier" {
    return None;
  }
  symbols
    .get(&node_text(object, source), &node_text(property, source))
    .map(str::to_owned)
}

fn event_pattern_literal(
  decorator: TsNode,
  source: &str,
  symbols: &TopicSymbols,
) -> Option<(String, u32)> {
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
  if name != "EventPattern" {
    return None;
  }
  let args = inner.child_by_field_name("arguments")?;
  topic_site(args.named_child(0)?, source, symbols)
}

fn collect_class_event_patterns(
  class: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  symbols: &TopicSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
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
    if member.kind() != "method_definition" {
      pending_decorators.clear();
      continue;
    }
    let Some(method_name) = member
      .child_by_field_name("name")
      .map(|n| node_text(n, source))
    else {
      pending_decorators.clear();
      continue;
    };
    if method_name == "constructor" {
      pending_decorators.clear();
      continue;
    }
    let mut decorators = pending_decorators.clone();
    pending_decorators.clear();
    for j in 0..member.named_child_count() {
      let child = member.named_child(j).unwrap();
      if child.kind() == "decorator" {
        decorators.push(child);
      }
    }
    let caller_id = fn_id(file_path, &format!("{class_name}.{method_name}"));
    if !known_fn_ids.contains(&caller_id) {
      continue;
    }
    for decorator in decorators {
      if let Some((topic, line)) = event_pattern_literal(decorator, source, symbols) {
        push_topic_node(nodes, &topic, file_path, line);
        push_edge(
          edges,
          &caller_id,
          &topic_id(&topic),
          "CONSUMES",
          file_path,
          line,
        );
      }
    }
  }
}

fn callee_method(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  match function.kind() {
    "identifier" => Some(node_text(function, source)),
    "member_expression" => function
      .child_by_field_name("property")
      .map(|n| node_text(n, source)),
    _ => None,
  }
}

fn first_object_arg(node: TsNode) -> Option<TsNode> {
  let args = node.child_by_field_name("arguments")?;
  let first = args.named_child(0)?;
  if first.kind() == "object" {
    Some(first)
  } else {
    None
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

fn object_prop_topic(
  object: TsNode,
  source: &str,
  symbols: &TopicSymbols,
) -> Option<(String, u32)> {
  pair_value(object, source, "topic").and_then(|value| topic_site(value, source, symbols))
}

fn object_prop_string_array(object: TsNode, source: &str, key: &str) -> Option<Vec<(String, u32)>> {
  let value = pair_value(object, source, key)?;
  if value.kind() != "array" {
    return None;
  }
  let mut out = Vec::new();
  for i in 0..value.named_child_count() {
    let child = value.named_child(i).unwrap();
    if let Some(text) = string_literal_text(child, source) {
      out.push((text, line_number(child.start_position().row)));
    }
  }
  if out.is_empty() {
    None
  } else {
    Some(out)
  }
}

fn pair_value<'a>(object: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i).unwrap();
    if child.kind() != "pair" {
      continue;
    }
    let Some(pair_key) = pair_key(child, source) else {
      continue;
    };
    if pair_key == key {
      return child.child_by_field_name("value");
    }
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

fn push_topic_node(nodes: &mut Vec<Node>, name: &str, path: &str, line: u32) {
  let id = topic_id(name);
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  nodes.push(Node {
    id,
    kind: "topic".to_owned(),
    name: Some(name.to_owned()),
    path: Some(path.to_owned()),
    line: Some(line),
  });
}

fn push_edge(edges: &mut Vec<Edge>, src: &str, dst: &str, kind: &str, file_path: &str, line: u32) {
  if edges
    .iter()
    .any(|e| e.src == src && e.dst == dst && e.kind == kind)
  {
    return;
  }
  edges.push(Edge::new(src, dst, kind, CONFIDENCE).observed(file_path, line));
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
      "ctxspan-kafka-extract-{}-{}",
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
    let result = KafkaExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn send_publishes_topic() {
    let result = extract_with_seed(
      &[(
        "src/publisher.ts",
        "export async function publishUser(producer) { await producer.send({ topic: 'user.created', messages: [] }); }",
      )],
      &["fn:src/publisher.ts#publishUser"],
    );
    assert!(result.nodes.iter().any(|n| n.id == "topic:user.created"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "PUBLISHES"
        && e.src == "fn:src/publisher.ts#publishUser"
        && e.dst == "topic:user.created"
        && (e.confidence - CONFIDENCE).abs() < f32::EPSILON
    }));
  }

  #[test]
  fn subscribe_consumes_topic() {
    let result = extract_with_seed(
      &[(
        "src/consumer.ts",
        "export async function run(consumer) { await consumer.subscribe({ topic: 'user.created' }); }",
      )],
      &["fn:src/consumer.ts#run"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES" && e.src == "fn:src/consumer.ts#run" && e.dst == "topic:user.created"
    }));
  }

  #[test]
  fn subscribe_topics_array() {
    let result = extract_with_seed(
      &[(
        "src/consumer.ts",
        "export async function run(consumer) { await consumer.subscribe({ topics: ['a', 'b'] }); }",
      )],
      &["fn:src/consumer.ts#run"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES" && e.src == "fn:src/consumer.ts#run" && e.dst == "topic:a"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES" && e.src == "fn:src/consumer.ts#run" && e.dst == "topic:b"
    }));
  }

  #[test]
  fn skips_ident_topic() {
    let result = extract_with_seed(
      &[(
        "src/publisher.ts",
        "export async function skipDynamic(producer, dynamicTopic) { await producer.send({ topic: dynamicTopic, messages: [] }); }",
      )],
      &["fn:src/publisher.ts#skipDynamic"],
    );
    assert!(result.nodes.is_empty());
    assert!(result.edges.is_empty());
  }

  #[test]
  fn skips_interpolated_template() {
    let result = extract_with_seed(
      &[(
        "src/publisher.ts",
        "export async function skipInterp(producer, name) { await producer.send({ topic: `user.${name}`, messages: [] }); }",
      )],
      &["fn:src/publisher.ts#skipInterp"],
    );
    assert!(result.nodes.is_empty());
    assert!(result.edges.is_empty());
  }

  #[test]
  fn static_template_topic() {
    let result = extract_with_seed(
      &[(
        "src/publisher.ts",
        "export async function publishUser(producer) { await producer.send({ topic: `user.created`, messages: [] }); }",
      )],
      &["fn:src/publisher.ts#publishUser"],
    );
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "PUBLISHES" && e.dst == "topic:user.created" }));
  }

  #[test]
  fn class_method_enclosing_fn() {
    let result = extract_with_seed(
      &[(
        "src/worker.ts",
        "export class Worker {\n  async run(consumer) { await consumer.subscribe({ topic: 'user.created' }); }\n}",
      )],
      &["fn:src/worker.ts#Worker.run"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES"
        && e.src == "fn:src/worker.ts#Worker.run"
        && e.dst == "topic:user.created"
    }));
  }

  #[test]
  fn nest_kafka_client_emit_publishes() {
    let result = extract_with_seed(
      &[(
        "src/user.service.ts",
        "export class UserService {\n  create() { this.kafkaClient.emit('user.created', { id: 1 }); }\n}",
      )],
      &["fn:src/user.service.ts#UserService.create"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "PUBLISHES"
        && e.src == "fn:src/user.service.ts#UserService.create"
        && e.dst == "topic:user.created"
    }));
  }

  #[test]
  fn event_emitter_emit_is_not_kafka() {
    let result = extract_with_seed(
      &[(
        "src/bus.ts",
        "export function fire(emitter) { emitter.emit('user.created', {}); }",
      )],
      &["fn:src/bus.ts#fire"],
    );
    assert!(result.nodes.is_empty());
    assert!(result.edges.is_empty());
  }

  #[test]
  fn event_pattern_literal_consumes() {
    let result = extract_with_seed(
      &[(
        "src/mail.events.ts",
        "export class MailEvents {\n  @EventPattern('user.created')\n  onCreated() {}\n}",
      )],
      &["fn:src/mail.events.ts#MailEvents.onCreated"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES"
        && e.src == "fn:src/mail.events.ts#MailEvents.onCreated"
        && e.dst == "topic:user.created"
    }));
  }

  #[test]
  fn unique_const_member_send() {
    let result = extract_with_seed(
      &[
        (
          "src/topics.ts",
          "export const KafkaTopics = { UserCreated: 'user.created' } as const;\n",
        ),
        (
          "src/publisher.ts",
          "export async function publishUser(producer) { await producer.send({ topic: KafkaTopics.UserCreated, messages: [] }); }",
        ),
      ],
      &["fn:src/publisher.ts#publishUser"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "PUBLISHES"
        && e.src == "fn:src/publisher.ts#publishUser"
        && e.dst == "topic:user.created"
    }));
  }

  #[test]
  fn unique_enum_event_pattern() {
    let result = extract_with_seed(
      &[
        (
          "src/topics.ts",
          "export enum KafkaTopics { UserCreated = 'user.created' }\n",
        ),
        (
          "src/mail.events.ts",
          "export class MailEvents {\n  @EventPattern(KafkaTopics.UserCreated)\n  onCreated() {}\n}",
        ),
      ],
      &["fn:src/mail.events.ts#MailEvents.onCreated"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES"
        && e.src == "fn:src/mail.events.ts#MailEvents.onCreated"
        && e.dst == "topic:user.created"
    }));
  }

  #[test]
  fn unique_const_emit() {
    let result = extract_with_seed(
      &[
        (
          "src/topics.ts",
          "export const KafkaTopics = { UserCreated: 'user.created' } as const;\n",
        ),
        (
          "src/user.service.ts",
          "export class UserService {\n  create() { this.kafkaClient.emit(KafkaTopics.UserCreated, { id: 1 }); }\n}",
        ),
      ],
      &["fn:src/user.service.ts#UserService.create"],
    );
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "PUBLISHES" && e.dst == "topic:user.created" }));
  }

  #[test]
  fn ambiguous_member_skipped() {
    let result = extract_with_seed(
      &[
        (
          "src/a.ts",
          "export const KafkaTopics = { UserCreated: 'user.created' } as const;\n",
        ),
        (
          "src/b.ts",
          "export const KafkaTopics = { UserCreated: 'other.topic' } as const;\n",
        ),
        (
          "src/publisher.ts",
          "export async function publishUser(producer) { await producer.send({ topic: KafkaTopics.UserCreated, messages: [] }); }",
        ),
      ],
      &["fn:src/publisher.ts#publishUser"],
    );
    assert!(result.nodes.is_empty());
    assert!(result.edges.is_empty());
  }
}
