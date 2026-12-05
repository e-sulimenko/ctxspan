mod ids;
mod parse;

use std::collections::HashSet;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{binding_id, exchange_id, queue_id};
use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.80;
pub const CONFIDENCE_BINDS: f32 = 0.90;

#[derive(Debug, Default, Clone, Copy)]
pub struct RabbitMqExtractor;

impl Extractor for RabbitMqExtractor {
  fn name(&self) -> &str {
    "rabbitmq"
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

    let mut symbols = NameSymbols::default();
    for (_file_path, source, tree) in &parsed {
      collect_name_symbols(tree.root_node(), source, &mut symbols);
    }

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for (file_path, source, tree) in &parsed {
      collect_amqp(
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

#[derive(Debug, Default)]
struct NameSymbols {
  members: std::collections::HashMap<(String, String), Option<String>>,
}

impl NameSymbols {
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

fn collect_name_symbols(node: TsNode, source: &str, symbols: &mut NameSymbols) {
  match node.kind() {
    "enum_declaration" => collect_enum_members(node, source, symbols),
    "variable_declarator" => collect_const_object_members(node, source, symbols),
    _ => {}
  }
  for i in 0..node.named_child_count() {
    collect_name_symbols(node.named_child(i).unwrap(), source, symbols);
  }
}

fn collect_enum_members(node: TsNode, source: &str, symbols: &mut NameSymbols) {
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

fn collect_const_object_members(node: TsNode, source: &str, symbols: &mut NameSymbols) {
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
    let key_text = node_text(key, source)
      .trim_matches(|c| c == '"' || c == '\'')
      .to_owned();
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

fn collect_amqp(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  symbols: &NameSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  if node.kind() == "call_expression" {
    apply_call(node, source, file_path, known_fn_ids, symbols, nodes, edges);
  }
  for i in 0..node.named_child_count() {
    collect_amqp(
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

fn apply_call(
  node: TsNode,
  source: &str,
  file_path: &str,
  known_fn_ids: &HashSet<String>,
  symbols: &NameSymbols,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let Some(method) = callee_method(node, source) else {
    return;
  };
  match method.as_str() {
    "assertExchange" => {
      if let Some((name, line)) = nth_name_site(node, source, symbols, 0) {
        push_named(
          nodes,
          &exchange_id(&name),
          "exchange",
          &name,
          file_path,
          line,
        );
      }
    }
    "assertQueue" => {
      if let Some((name, line)) = nth_name_site(node, source, symbols, 0) {
        push_named(nodes, &queue_id(&name), "queue", &name, file_path, line);
      }
    }
    "bindQueue" => {
      let Some((queue, queue_line)) = nth_name_site(node, source, symbols, 0) else {
        return;
      };
      let Some((exchange, exchange_line)) = nth_name_site(node, source, symbols, 1) else {
        return;
      };
      let (routing_key, binding_line) = match nth_arg(node, 2) {
        None => (String::new(), line_number(node.start_position().row)),
        Some(arg) => {
          let site = unwrap_ts_value(arg);
          match resolve_name(site, source, symbols) {
            Some(key) => (key, line_number(site.start_position().row)),
            None => return,
          }
        }
      };
      push_named(
        nodes,
        &exchange_id(&exchange),
        "exchange",
        &exchange,
        file_path,
        exchange_line,
      );
      push_named(
        nodes,
        &queue_id(&queue),
        "queue",
        &queue,
        file_path,
        queue_line,
      );
      let bid = binding_id(&exchange, &queue, &routing_key);
      let bname = format!("{exchange}→{queue}@{routing_key}");
      push_named(nodes, &bid, "binding", &bname, file_path, binding_line);
      push_edge(
        edges,
        &exchange_id(&exchange),
        &queue_id(&queue),
        "BINDS",
        CONFIDENCE_BINDS,
        None,
      );
    }
    "publish" => {
      let Some((exchange, line)) = nth_name_site(node, source, symbols, 0) else {
        return;
      };
      let Some(caller) = enclosing_fn_id(node, source, file_path, known_fn_ids) else {
        return;
      };
      push_named(
        nodes,
        &exchange_id(&exchange),
        "exchange",
        &exchange,
        file_path,
        line,
      );
      push_edge(
        edges,
        &caller,
        &exchange_id(&exchange),
        "PUBLISHES",
        CONFIDENCE,
        Some((file_path, line)),
      );
    }
    "sendToQueue" => {
      let Some((queue, line)) = nth_name_site(node, source, symbols, 0) else {
        return;
      };
      let Some(caller) = enclosing_fn_id(node, source, file_path, known_fn_ids) else {
        return;
      };
      push_named(nodes, &queue_id(&queue), "queue", &queue, file_path, line);
      push_edge(
        edges,
        &caller,
        &queue_id(&queue),
        "PUBLISHES",
        CONFIDENCE,
        Some((file_path, line)),
      );
    }
    "consume" => {
      let Some((queue, line)) = nth_name_site(node, source, symbols, 0) else {
        return;
      };
      let Some(caller) = enclosing_fn_id(node, source, file_path, known_fn_ids) else {
        return;
      };
      push_named(nodes, &queue_id(&queue), "queue", &queue, file_path, line);
      push_edge(
        edges,
        &caller,
        &queue_id(&queue),
        "CONSUMES",
        CONFIDENCE,
        Some((file_path, line)),
      );
    }
    _ => {}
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

fn nth_name_site(
  node: TsNode,
  source: &str,
  symbols: &NameSymbols,
  index: usize,
) -> Option<(String, u32)> {
  let arg = nth_arg(node, index)?;
  let site = unwrap_ts_value(arg);
  let name = resolve_name(site, source, symbols).filter(|s| !s.is_empty())?;
  Some((name, line_number(site.start_position().row)))
}

fn nth_arg(node: TsNode, index: usize) -> Option<TsNode> {
  let args = node.child_by_field_name("arguments")?;
  args.named_child(index)
}

fn resolve_name(node: TsNode, source: &str, symbols: &NameSymbols) -> Option<String> {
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

fn push_named(nodes: &mut Vec<Node>, id: &str, kind: &str, name: &str, path: &str, line: u32) {
  if nodes.iter().any(|n| n.id == id) {
    return;
  }
  nodes.push(Node {
    id: id.to_owned(),
    kind: kind.to_owned(),
    name: Some(name.to_owned()),
    path: Some(path.to_owned()),
    line: Some(line),
  });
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
      "ctxspan-rabbitmq-extract-{}-{}",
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
    let result = RabbitMqExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn topology_bind_and_publish_consume() {
    let result = extract_with_seed(
      &[
        (
          "src/topology.ts",
          "export async function setup(ch) {\n  await ch.assertExchange('events', 'topic');\n  await ch.assertQueue('email.send');\n  await ch.bindQueue('email.send', 'events', 'email.send');\n}\n",
        ),
        (
          "src/publisher.ts",
          "export async function publishEmail(ch, body) {\n  ch.publish('events', 'email.send', body);\n}\n",
        ),
        (
          "src/consumer.ts",
          "export async function listenEmail(ch) {\n  await ch.consume('email.send', (msg) => {});\n}\n",
        ),
      ],
      &[
        "fn:src/topology.ts#setup",
        "fn:src/publisher.ts#publishEmail",
        "fn:src/consumer.ts#listenEmail",
      ],
    );
    assert!(result.nodes.iter().any(|n| n.id == "exchange:events"));
    assert!(result.nodes.iter().any(|n| n.id == "queue:email.send"));
    assert!(result
      .nodes
      .iter()
      .any(|n| n.id == "binding:events→email.send@email.send"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "BINDS" && e.src == "exchange:events" && e.dst == "queue:email.send" }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "PUBLISHES"
        && e.src == "fn:src/publisher.ts#publishEmail"
        && e.dst == "exchange:events"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES"
        && e.src == "fn:src/consumer.ts#listenEmail"
        && e.dst == "queue:email.send"
    }));
  }

  #[test]
  fn send_to_queue() {
    let result = extract_with_seed(
      &[(
        "src/direct.ts",
        "export function send(ch, buf) { ch.sendToQueue('jobs', buf); }\n",
      )],
      &["fn:src/direct.ts#send"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "PUBLISHES" && e.src == "fn:src/direct.ts#send" && e.dst == "queue:jobs"
    }));
  }

  #[test]
  fn skips_ident_and_interp() {
    let result = extract_with_seed(
      &[(
        "src/skip.ts",
        "export function bad(ch, q, name) {\n  ch.assertQueue(q);\n  ch.consume(`email.${name}`, () => {});\n}\n",
      )],
      &["fn:src/skip.ts#bad"],
    );
    assert!(result.nodes.is_empty());
    assert!(result.edges.is_empty());
  }

  #[test]
  fn unique_const_member() {
    let result = extract_with_seed(
      &[
        (
          "src/names.ts",
          "export const Queues = { EmailSend: 'email.send' } as const;\n",
        ),
        (
          "src/consumer.ts",
          "export function listen(ch) { ch.consume(Queues.EmailSend, () => {}); }\n",
        ),
      ],
      &["fn:src/consumer.ts#listen"],
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "CONSUMES" && e.src == "fn:src/consumer.ts#listen" && e.dst == "queue:email.send"
    }));
  }
}
