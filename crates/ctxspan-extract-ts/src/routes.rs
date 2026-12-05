use ctxspan_core::line_number;
use tree_sitter::Node as TsNode;

/// Express/Fastify verbs whose last argument may be an inline handler.
const HTTP_METHODS: &[&str] = &["get", "post", "put", "patch", "delete"];

/// `router.post('/path', mw, async (req, res) => {})` — the final inline handler.
/// The node is named after the route so the Express extractor can point
/// `HANDLES` at it (`fn:file#POST /path`) instead of the first middleware.
pub struct InlineRouteHandler<'a> {
  pub name: String,
  pub line: u32,
  pub body: TsNode<'a>,
}

pub fn inline_route_handler<'a>(node: TsNode<'a>, source: &str) -> Option<InlineRouteHandler<'a>> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  if function.kind() != "member_expression" {
    return None;
  }
  let property = function.child_by_field_name("property")?;
  let method = node_text(property, source);
  if !HTTP_METHODS.contains(&method.as_str()) {
    return None;
  }
  let args = node.child_by_field_name("arguments")?;
  let path = path_literal(args.named_child(0)?, source)?;
  let last = args.named_child(args.named_child_count().checked_sub(1)?)?;
  if !is_function_expression(last) {
    return None;
  }
  Some(InlineRouteHandler {
    name: format!("{} {}", method.to_ascii_uppercase(), path),
    line: line_number(last.start_position().row),
    body: last.child_by_field_name("body")?,
  })
}

fn is_function_expression(node: TsNode) -> bool {
  matches!(
    node.kind(),
    "arrow_function" | "function" | "function_expression"
  )
}

fn path_literal(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "string" {
    return None;
  }
  let text = node_text(node, source);
  let bytes = text.as_bytes();
  if bytes.len() < 2 {
    return None;
  }
  let quote = bytes[0];
  if quote != b'\'' && quote != b'"' {
    return None;
  }
  let inner = &text[1..text.len() - 1];
  inner.starts_with('/').then(|| inner.to_owned())
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}
