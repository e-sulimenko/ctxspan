mod parse;

use std::collections::HashMap;
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::parse::{is_ts_file, parse_source};

pub const CONFIDENCE: f32 = 0.90;

const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NextKind {
  AppRoute,
  AppPage,
  PagesApi,
  PagesPage,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NextJsExtractor;

impl Extractor for NextJsExtractor {
  fn name(&self) -> &str {
    "nextjs"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path))
      .cloned()
      .collect()
  }

  fn per_file_independent(&self) -> bool {
    true
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    // `src/pages/**` is also a common Create React App layout. Without a stack
    // gate this extractor invents Next.js routes in a CRA app and pollutes
    // `coverage` / `route_to_data` with URLs that do not exist.
    if !is_next_repo(&repo_root) {
      return Ok(ExtractResult::default());
    }

    let seed_fns: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .cloned()
      .collect();
    let resolver = HandlerResolver::from_seed(&seed_fns);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();

    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let Some((url, kind)) = url_and_kind(&file_path) else {
        continue;
      };
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let tree = parse_source(&source, &file_path)?;
      let exports = collect_exports(tree.root_node(), &source);
      match kind {
        NextKind::AppRoute => {
          for (method, line) in &exports.named {
            if let Some(fn_id) = resolver.resolve(&file_path, method) {
              push_route(
                &mut nodes, &mut edges, method, &url, &fn_id, &file_path, *line,
              );
            }
          }
        }
        NextKind::AppPage | NextKind::PagesPage | NextKind::PagesApi => {
          let handler = exports
            .default_name
            .as_deref()
            .and_then(|name| resolver.resolve(&file_path, name))
            .or_else(|| resolver.resolve(&file_path, "default"));
          if let (Some(fn_id), Some(line)) = (handler, exports.default_line) {
            push_route(
              &mut nodes, &mut edges, "GET", &url, &fn_id, &file_path, line,
            );
          }
        }
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

struct HandlerResolver {
  by_path_name: HashMap<(String, String), String>,
}

impl HandlerResolver {
  fn from_seed(seed_fns: &[Node]) -> Self {
    let mut by_path_name = HashMap::new();
    for node in seed_fns {
      let Some(name) = fn_name(node) else {
        continue;
      };
      if let Some(path) = node.path.clone() {
        by_path_name.insert((path, name), node.id.clone());
      }
    }
    Self { by_path_name }
  }

  fn resolve(&self, file_path: &str, name: &str) -> Option<String> {
    self
      .by_path_name
      .get(&(file_path.to_owned(), name.to_owned()))
      .cloned()
  }
}

fn fn_name(node: &Node) -> Option<String> {
  if let Some(name) = node.name.clone() {
    return Some(name);
  }
  let id = node.id.strip_prefix("fn:")?;
  id.rsplit_once('#').map(|(_, name)| name.to_owned())
}

struct FileExports {
  named: Vec<(String, u32)>,
  default_name: Option<String>,
  default_line: Option<u32>,
}

fn collect_exports(node: TsNode, source: &str) -> FileExports {
  let mut out = FileExports {
    named: Vec::new(),
    default_name: None,
    default_line: None,
  };
  walk_exports(node, source, &mut out);
  out
}

fn walk_exports(node: TsNode, source: &str, out: &mut FileExports) {
  if node.kind() == "export_statement" {
    if is_default_export(node) {
      if out.default_name.is_none() {
        out.default_name = default_export_fn_name(node, source);
        out.default_line = Some(default_export_line(node));
      }
    } else if let Some(decl) = node.child_by_field_name("declaration") {
      push_named_from_decl(decl, source, out);
    }
  }
  for i in 0..node.named_child_count() {
    walk_exports(node.named_child(i).unwrap(), source, out);
  }
}

fn is_default_export(node: TsNode) -> bool {
  for i in 0..node.child_count() {
    if node.child(i).unwrap().kind() == "default" {
      return true;
    }
  }
  false
}

fn default_export_line(node: TsNode) -> u32 {
  if let Some(decl) = node.child_by_field_name("declaration") {
    return line_number(decl.start_position().row);
  }
  if let Some(val) = node.child_by_field_name("value") {
    return line_number(val.start_position().row);
  }
  line_number(node.start_position().row)
}

fn default_export_fn_name(node: TsNode, source: &str) -> Option<String> {
  if let Some(decl) = node.child_by_field_name("declaration") {
    if matches!(
      decl.kind(),
      "function_declaration" | "generator_function_declaration"
    ) {
      if let Some(name) = decl.child_by_field_name("name") {
        let text = node_text(name, source);
        if !text.is_empty() {
          return Some(text);
        }
      }
    }
  }
  if let Some(val) = node.child_by_field_name("value") {
    if is_function_like(val) {
      return Some("default".to_owned());
    }
  }
  Some("default".to_owned())
}

fn push_named_from_decl(decl: TsNode, source: &str, out: &mut FileExports) {
  match decl.kind() {
    "function_declaration" | "generator_function_declaration" => {
      if let Some(name) = decl.child_by_field_name("name") {
        let text = node_text(name, source);
        if HTTP_METHODS.contains(&text.as_str()) && !out.named.iter().any(|(n, _)| n == &text) {
          out
            .named
            .push((text, line_number(decl.start_position().row)));
        }
      }
    }
    "lexical_declaration" | "variable_declaration" => {
      for i in 0..decl.named_child_count() {
        let child = decl.named_child(i).unwrap();
        if child.kind() != "variable_declarator" {
          continue;
        }
        let Some(name_node) = child.child_by_field_name("name") else {
          continue;
        };
        if name_node.kind() != "identifier" {
          continue;
        }
        let Some(value) = child.child_by_field_name("value") else {
          continue;
        };
        if !is_function_like(value) {
          continue;
        }
        let text = node_text(name_node, source);
        if HTTP_METHODS.contains(&text.as_str()) && !out.named.iter().any(|(n, _)| n == &text) {
          out
            .named
            .push((text, line_number(child.start_position().row)));
        }
      }
    }
    _ => {}
  }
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

/// Next.js is only claimed when the project says so. A missing `package.json`
/// means a fixture or a bare source tree: keep the path heuristics for those,
/// but never invent routes in a real non-Next package.
fn is_next_repo(repo_root: &std::path::Path) -> bool {
  let package = repo_root.join("package.json");
  if let Ok(text) = fs::read_to_string(&package) {
    if text.contains("\"next\":") {
      return true;
    }
    return ["next.config.js", "next.config.mjs", "next.config.ts"]
      .iter()
      .any(|name| repo_root.join(name).exists());
  }
  true
}

fn url_and_kind(file_path: &str) -> Option<(String, NextKind)> {
  let parts: Vec<&str> = file_path.split('/').filter(|s| !s.is_empty()).collect();
  let file_name = *parts.last()?;
  let (stem, ext) = file_name.rsplit_once('.')?;
  if !matches!(ext, "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs") {
    return None;
  }

  if let Some(i) = parts.iter().position(|p| *p == "app") {
    let after = &parts[i + 1..parts.len() - 1];
    let kind = match stem {
      "route" => NextKind::AppRoute,
      "page" => NextKind::AppPage,
      _ => return None,
    };
    let url = join_app_segments(after)?;
    return Some((url, kind));
  }

  if let Some(i) = parts.iter().position(|p| *p == "pages") {
    if matches!(stem, "_app" | "_document" | "_error" | "_middleware") {
      return None;
    }
    let after_dirs = &parts[i + 1..parts.len() - 1];
    let is_api =
      after_dirs.first().copied() == Some("api") || stem == "api" && after_dirs.is_empty();
    let mut segs: Vec<&str> = after_dirs.to_vec();
    if stem != "index" && stem != "api" {
      segs.push(stem);
    }
    if stem == "api" && after_dirs.is_empty() {
      segs.push("api");
    }
    let url = join_pages_segments(&segs)?;
    let kind = if is_api {
      NextKind::PagesApi
    } else {
      NextKind::PagesPage
    };
    return Some((url, kind));
  }

  None
}

fn join_app_segments(parts: &[&str]) -> Option<String> {
  let mut segs = Vec::new();
  for part in parts {
    if part.starts_with('_') {
      return None;
    }
    if part.starts_with("(.") || part.starts_with("(..") {
      return None;
    }
    if part.starts_with('@') {
      continue;
    }
    if part.starts_with('(') && part.ends_with(')') {
      continue;
    }
    segs.push(dynamic_segment(part)?);
  }
  Some(join_url(&segs))
}

fn join_pages_segments(parts: &[&str]) -> Option<String> {
  let mut segs = Vec::new();
  for part in parts {
    if part.starts_with('_') {
      return None;
    }
    segs.push(dynamic_segment(part)?);
  }
  Some(join_url(&segs))
}

fn dynamic_segment(part: &str) -> Option<String> {
  if let Some(inner) = part
    .strip_prefix("[[...")
    .and_then(|s| s.strip_suffix("]]"))
  {
    return Some(format!(":{inner}*"));
  }
  if let Some(inner) = part.strip_prefix("[...").and_then(|s| s.strip_suffix(']')) {
    return Some(format!(":{inner}*"));
  }
  if let Some(inner) = part.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
    if inner.contains('[') || inner.contains('.') {
      return None;
    }
    return Some(format!(":{inner}"));
  }
  if part.contains('[') {
    return None;
  }
  Some(part.to_owned())
}

fn join_url(segs: &[String]) -> String {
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

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed_fns: &[&str]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-nextjs-extract-{}-{}",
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
      .map(|id| {
        let name = id.rsplit('#').next().unwrap().to_owned();
        let path = id
          .strip_prefix("fn:")
          .and_then(|s| s.rsplit_once('#').map(|(p, _)| p.to_owned()));
        Node {
          id: (*id).to_owned(),
          kind: "fn".to_owned(),
          name: Some(name),
          path,

          line: None,
        }
      })
      .collect();
    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed_nodes,
      Vec::new(),
    );
    let result = NextJsExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn has_handles(result: &ExtractResult, route: &str, fn_id: &str) -> bool {
    result
      .edges
      .iter()
      .any(|e| e.kind == "HANDLES" && e.src == route && e.dst == fn_id)
  }

  #[test]
  fn app_route_get_post() {
    let result = extract_with_seed(
      &[(
        "app/api/users/route.ts",
        "export async function GET() { return Response.json([]); }\nexport async function POST() { return Response.json({}); }\n",
      )],
      &[
        "fn:app/api/users/route.ts#GET",
        "fn:app/api/users/route.ts#POST",
      ],
    );
    assert!(has_handles(
      &result,
      "route:GET /api/users",
      "fn:app/api/users/route.ts#GET"
    ));
    assert!(has_handles(
      &result,
      "route:POST /api/users",
      "fn:app/api/users/route.ts#POST"
    ));
  }

  #[test]
  fn app_dynamic_and_src_prefix() {
    let result = extract_with_seed(
      &[(
        "src/app/api/users/[id]/route.ts",
        "export async function GET() { return Response.json({}); }\n",
      )],
      &["fn:src/app/api/users/[id]/route.ts#GET"],
    );
    assert!(has_handles(
      &result,
      "route:GET /api/users/:id",
      "fn:src/app/api/users/[id]/route.ts#GET"
    ));
  }

  #[test]
  fn app_page_default_and_group() {
    let result = extract_with_seed(
      &[(
        "app/(shop)/users/page.tsx",
        "export default function Page() { return <div/>; }\n",
      )],
      &["fn:app/(shop)/users/page.tsx#Page"],
    );
    assert!(has_handles(
      &result,
      "route:GET /users",
      "fn:app/(shop)/users/page.tsx#Page"
    ));
  }

  #[test]
  fn pages_api_default() {
    let result = extract_with_seed(
      &[(
        "pages/api/health.ts",
        "export default function handler(req, res) { res.end('ok'); }\n",
      )],
      &["fn:pages/api/health.ts#handler"],
    );
    assert!(has_handles(
      &result,
      "route:GET /api/health",
      "fn:pages/api/health.ts#handler"
    ));
  }

  #[test]
  fn skips_layout_and_private() {
    let result = extract_with_seed(
      &[
        (
          "app/layout.tsx",
          "export default function Root() { return null; }\n",
        ),
        (
          "app/_lib/page.tsx",
          "export default function Hidden() { return null; }\n",
        ),
      ],
      &["fn:app/layout.tsx#Root", "fn:app/_lib/page.tsx#Hidden"],
    );
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn skips_ident_like_dynamic() {
    assert_eq!(
      url_and_kind("app/api/[...slug]/route.ts").unwrap().0,
      "/api/:slug*"
    );
    assert!(url_and_kind("app/layout.tsx").is_none());
    assert!(url_and_kind("app/(.)photo/page.tsx").is_none());
  }

  #[test]
  fn cra_package_does_not_get_next_routes() {
    let result = extract_with_seed(
      &[
        (
          "package.json",
          r#"{"name":"cra-app","dependencies":{"react":"^18.0.0"}}"#,
        ),
        (
          "src/pages/Error/Error404.tsx",
          "export default function Error404() { return null; }\n",
        ),
      ],
      &["fn:src/pages/Error/Error404.tsx#Error404"],
    );
    assert!(
      result.nodes.is_empty(),
      "CRA app must not produce Next.js routes: {:?}",
      result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()
    );
  }

  #[test]
  fn next_package_keeps_routes() {
    let result = extract_with_seed(
      &[
        (
          "package.json",
          r#"{"name":"next-app","dependencies":{"next":"^14.0.0"}}"#,
        ),
        (
          "src/pages/Users.tsx",
          "export default function Users() { return null; }\n",
        ),
      ],
      &["fn:src/pages/Users.tsx#Users"],
    );
    assert!(has_handles(
      &result,
      "route:GET /Users",
      "fn:src/pages/Users.tsx#Users"
    ));
  }
}
