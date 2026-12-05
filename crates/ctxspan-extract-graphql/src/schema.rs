use ctxspan_core::{Edge, Node};

pub const SCHEMA_CONFIDENCE: f32 = 0.85;

struct TypeDef {
  name: String,
  fields: Vec<String>,
}

pub fn extract_schema(source: &str, file_path: &str, nodes: &mut Vec<Node>, edges: &mut Vec<Edge>) {
  let file_id = format!("file:{file_path}");
  let file_name = file_path.rsplit('/').next().unwrap_or(file_path).to_owned();
  push_node(
    nodes,
    Node {
      id: file_id.clone(),
      kind: "file".to_owned(),
      name: Some(file_name),
      path: Some(file_path.to_owned()),

      line: None,
    },
  );

  for typedef in parse_type_defs(source) {
    if typedef.name == "Query" || typedef.name == "Mutation" || typedef.name == "Subscription" {
      for field in typedef.fields {
        let id = format!("gql:{}.{}", typedef.name, field);
        let name = format!("{}.{}", typedef.name, field);
        push_node(
          nodes,
          Node {
            id: id.clone(),
            kind: "gql".to_owned(),
            name: Some(name),
            path: Some(file_path.to_owned()),

            line: None,
          },
        );
        push_edge(
          edges,
          Edge::new(file_id.clone(), id, "DEFINES", SCHEMA_CONFIDENCE),
        );
      }
    } else {
      let id = format!("gql_type:{}", typedef.name);
      push_node(
        nodes,
        Node {
          id: id.clone(),
          kind: "gql_type".to_owned(),
          name: Some(typedef.name.clone()),
          path: Some(file_path.to_owned()),

          line: None,
        },
      );
      push_edge(
        edges,
        Edge::new(file_id.clone(), id, "DEFINES", SCHEMA_CONFIDENCE),
      );
    }
  }
}

fn parse_type_defs(source: &str) -> Vec<TypeDef> {
  let stripped = strip_graphql_noise(source);
  let chars: Vec<char> = stripped.chars().collect();
  let mut i = 0;
  let mut depth = 0usize;
  let mut out = Vec::new();

  while i < chars.len() {
    skip_ws(&chars, &mut i);
    if i >= chars.len() {
      break;
    }
    // Only a top-level `type X {` is a schema definition. Client documents
    // have a field literally named `type` inside a selection set; treating it
    // as a definition produced fake `gql_type:status` nodes.
    if depth == 0 && starts_with_word(&chars, i, "type") {
      i += 4;
      skip_ws(&chars, &mut i);
      let Some(name) = read_ident(&chars, &mut i) else {
        continue;
      };
      while i < chars.len() && chars[i] != '{' {
        i += 1;
      }
      if i >= chars.len() {
        break;
      }
      i += 1;
      let fields = parse_fields(&chars, &mut i);
      out.push(TypeDef { name, fields });
    } else if chars[i] == '{' {
      depth += 1;
      i += 1;
    } else if chars[i] == '}' {
      depth = depth.saturating_sub(1);
      i += 1;
    } else if is_ident_start(chars[i]) {
      skip_ident(&chars, &mut i);
    } else {
      i += 1;
    }
  }
  out
}

fn parse_fields(chars: &[char], i: &mut usize) -> Vec<String> {
  let mut fields = Vec::new();
  while *i < chars.len() {
    skip_ws(chars, i);
    if *i >= chars.len() {
      break;
    }
    if chars[*i] == '}' {
      *i += 1;
      break;
    }
    let Some(name) = read_ident(chars, i) else {
      *i += 1;
      continue;
    };
    skip_ws(chars, i);
    if *i < chars.len() && chars[*i] == '(' {
      skip_balanced(chars, i, '(', ')');
      skip_ws(chars, i);
    }
    if *i < chars.len() && chars[*i] == ':' {
      *i += 1;
      skip_type(chars, i);
      skip_directives(chars, i);
      fields.push(name);
    }
  }
  fields
}

fn skip_type(chars: &[char], i: &mut usize) {
  skip_ws(chars, i);
  if *i >= chars.len() {
    return;
  }
  if chars[*i] == '[' {
    skip_balanced(chars, i, '[', ']');
    skip_ws(chars, i);
    if *i < chars.len() && chars[*i] == '!' {
      *i += 1;
    }
    return;
  }
  if is_ident_start(chars[*i]) {
    skip_ident(chars, i);
    while *i < chars.len() && chars[*i] == '.' {
      *i += 1;
      skip_ident(chars, i);
    }
    skip_ws(chars, i);
    if *i < chars.len() && chars[*i] == '!' {
      *i += 1;
    }
  }
}

fn skip_directives(chars: &[char], i: &mut usize) {
  loop {
    skip_ws(chars, i);
    if *i >= chars.len() || chars[*i] != '@' {
      break;
    }
    *i += 1;
    skip_ident(chars, i);
    skip_ws(chars, i);
    if *i < chars.len() && chars[*i] == '(' {
      skip_balanced(chars, i, '(', ')');
    }
  }
}

fn skip_balanced(chars: &[char], i: &mut usize, open: char, close: char) {
  if *i >= chars.len() || chars[*i] != open {
    return;
  }
  let mut depth = 0;
  while *i < chars.len() {
    if chars[*i] == open {
      depth += 1;
    } else if chars[*i] == close {
      depth -= 1;
      *i += 1;
      if depth == 0 {
        return;
      }
      continue;
    }
    *i += 1;
  }
}

fn strip_graphql_noise(source: &str) -> String {
  let chars: Vec<char> = source.chars().collect();
  let mut out = String::new();
  let mut i = 0;
  while i < chars.len() {
    if chars[i] == '#' {
      while i < chars.len() && chars[i] != '\n' {
        i += 1;
      }
      continue;
    }
    if chars[i] == '"' && i + 2 < chars.len() && chars[i + 1] == '"' && chars[i + 2] == '"' {
      i += 3;
      while i + 2 < chars.len() {
        if chars[i] == '"' && chars[i + 1] == '"' && chars[i + 2] == '"' {
          i += 3;
          break;
        }
        i += 1;
      }
      continue;
    }
    if chars[i] == '"' {
      out.push(chars[i]);
      i += 1;
      while i < chars.len() {
        out.push(chars[i]);
        if chars[i] == '\\' && i + 1 < chars.len() {
          out.push(chars[i + 1]);
          i += 2;
          continue;
        }
        if chars[i] == '"' {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    out.push(chars[i]);
    i += 1;
  }
  out
}

fn skip_ws(chars: &[char], i: &mut usize) {
  while *i < chars.len() && chars[*i].is_whitespace() {
    *i += 1;
  }
}

fn is_ident_start(c: char) -> bool {
  c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
  c.is_ascii_alphanumeric() || c == '_'
}

fn read_ident(chars: &[char], i: &mut usize) -> Option<String> {
  if *i >= chars.len() || !is_ident_start(chars[*i]) {
    return None;
  }
  let start = *i;
  skip_ident(chars, i);
  Some(chars[start..*i].iter().collect())
}

fn skip_ident(chars: &[char], i: &mut usize) {
  if *i < chars.len() && is_ident_start(chars[*i]) {
    *i += 1;
    while *i < chars.len() && is_ident_continue(chars[*i]) {
      *i += 1;
    }
  }
}

fn starts_with_word(chars: &[char], i: usize, word: &str) -> bool {
  let w: Vec<char> = word.chars().collect();
  if i + w.len() > chars.len() {
    return false;
  }
  if chars[i..i + w.len()] != w {
    return false;
  }
  let before_ok = i == 0 || !is_ident_continue(chars[i - 1]);
  let after = i + w.len();
  let after_ok = after >= chars.len() || !is_ident_continue(chars[after]);
  before_ok && after_ok
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if !nodes.iter().any(|n| n.id == node.id) {
    nodes.push(node);
  }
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

  #[test]
  fn schema_query_and_type() {
    let source = r#"
type User {
  user_id: ID
}

type Query {
  users: [User!]!
  user(id: ID!): User
}
"#;
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    extract_schema(source, "schema.graphql", &mut nodes, &mut edges);

    assert!(nodes.iter().any(|n| n.id == "gql_type:User"));
    assert!(nodes.iter().any(|n| n.id == "gql:Query.users"));
    assert!(nodes.iter().any(|n| n.id == "gql:Query.user"));
    assert!(edges.iter().any(|e| {
      e.src == "file:schema.graphql" && e.dst == "gql:Query.users" && e.kind == "DEFINES"
    }));
  }

  #[test]
  fn schema_subscription_type() {
    let source = r#"
type Subscription {
  userAdded: User
}
"#;
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    extract_schema(source, "schema.graphql", &mut nodes, &mut edges);
    assert!(nodes.iter().any(|n| n.id == "gql:Subscription.userAdded"));
    assert!(edges.iter().any(|e| {
      e.src == "file:schema.graphql" && e.dst == "gql:Subscription.userAdded" && e.kind == "DEFINES"
    }));
  }
}
