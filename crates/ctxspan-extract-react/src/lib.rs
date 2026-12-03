mod ids;
mod parse;

use std::collections::{HashMap, HashSet};
use std::fs;

use anyhow::{Context, Result};
use ctxspan_core::{line_number, Edge, ExtractContext, ExtractResult, Extractor, Node};
use tree_sitter::Node as TsNode;

use crate::ids::{
  component_id, file_id, hook_id, indexed_file_paths, is_package_specifier, resolve_module_file,
  resolve_relative_module, strip_ts_extension,
};
use crate::parse::{is_ts_file, parse_source};

pub const RENDERS_EXPLICIT: f32 = 0.85;
pub const RENDERS_CONDITIONAL: f32 = 0.70;
pub const USES_HOOK_CONFIDENCE: f32 = 0.85;
pub const DEFINES_CONFIDENCE: f32 = 0.90;

const BUILTIN_HOOKS: &[&str] = &[
  "useState",
  "useEffect",
  "useMemo",
  "useCallback",
  "useRef",
  "useContext",
  "useReducer",
  "useLayoutEffect",
  "useId",
  "useImperativeHandle",
  "useDebugValue",
  "useDeferredValue",
  "useTransition",
  "useSyncExternalStore",
  "useInsertionEffect",
  "useOptimistic",
  "useActionState",
  "useFormStatus",
  "use",
];

#[derive(Debug, Default, Clone, Copy)]
pub struct ReactComponentsExtractor;

impl Extractor for ReactComponentsExtractor {
  fn name(&self) -> &str {
    "react-components"
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());
    let indexed = indexed_file_paths(&ctx.files);

    let mut files = Vec::new();
    for relative in &ctx.files {
      if !is_ts_file(relative) {
        continue;
      }
      let absolute = repo_root.join(relative);
      let source =
        fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
      let file_path = relative.to_string_lossy().replace('\\', "/");
      let tree = parse_source(&source, &file_path)?;
      files.push(collect_file(
        tree.root_node(),
        &source,
        &file_path,
        &indexed,
      ));
    }

    Ok(emit_graph(&files))
  }
}

struct FileFacts {
  file_path: String,
  imports: HashMap<String, (String, String)>,
  /// Local names from `import … from 'pkg'` — unique-name must not bind these.
  package_bindings: HashSet<String>,
  lazy_bindings: HashMap<String, String>,
  components: Vec<ComponentFacts>,
  hooks: Vec<(String, u32)>,
}

struct ComponentFacts {
  name: String,
  line: u32,
  jsx_tags: Vec<(String, bool, u32)>,
  component_props: Vec<(String, u32)>,
  hook_calls: Vec<(String, u32)>,
}

fn collect_file(root: TsNode, source: &str, file_path: &str, indexed: &[String]) -> FileFacts {
  let mut facts = FileFacts {
    file_path: file_path.to_owned(),
    imports: HashMap::new(),
    package_bindings: HashSet::new(),
    lazy_bindings: HashMap::new(),
    components: Vec::new(),
    hooks: Vec::new(),
  };
  let mut react_lazy_names = HashSet::new();
  collect_imports(
    root,
    source,
    file_path,
    indexed,
    &mut facts.imports,
    &mut facts.package_bindings,
    &mut react_lazy_names,
  );
  collect_lazy_bindings(
    root,
    source,
    file_path,
    indexed,
    &react_lazy_names,
    &mut facts.lazy_bindings,
  );
  collect_symbols(root, source, &mut facts);
  facts
}

fn collect_symbols(node: TsNode, source: &str, facts: &mut FileFacts) {
  match node.kind() {
    "function_declaration" | "generator_function_declaration" => {
      if let Some(name) = field_name(node, source, "name") {
        consider_function_like(&name, node, node, source, facts);
      }
    }
    "class_declaration" => {
      if let Some(name) = field_name(node, source, "name") {
        if is_pascal_case(&name) && class_extends_component(node, source) {
          let mut component = collect_component(&name, node, source);
          component.line = line_number(node.start_position().row);
          facts.components.push(component);
        }
      }
    }
    "lexical_declaration" | "variable_declaration" => {
      collect_variable_symbols(node, source, facts);
    }
    _ => {}
  }

  for i in 0..node.named_child_count() {
    collect_symbols(node.named_child(i).unwrap(), source, facts);
  }
}

fn collect_variable_symbols(node: TsNode, source: &str, facts: &mut FileFacts) {
  for i in 0..node.named_child_count() {
    let child = node.named_child(i).unwrap();
    if child.kind() != "variable_declarator" {
      continue;
    }
    let Some(name_node) = child.child_by_field_name("name") else {
      continue;
    };
    if name_node.kind() != "identifier" {
      continue;
    }
    let name = node_text(name_node, source);
    let Some(value) = child.child_by_field_name("value") else {
      continue;
    };
    if !is_function_like(value) {
      continue;
    }
    consider_function_like(&name, value, child, source, facts);
  }
}

fn consider_function_like(
  name: &str,
  body_root: TsNode,
  decl: TsNode,
  source: &str,
  facts: &mut FileFacts,
) {
  let line = line_number(decl.start_position().row);
  if is_custom_hook(name) {
    facts.hooks.push((name.to_owned(), line));
    return;
  }
  if is_pascal_case(name) && contains_jsx(body_root) {
    let mut component = collect_component(name, body_root, source);
    component.line = line;
    facts.components.push(component);
  }
}

fn collect_component(name: &str, root: TsNode, source: &str) -> ComponentFacts {
  let mut jsx_tags = Vec::new();
  let mut component_props = Vec::new();
  let mut hook_calls = Vec::new();
  walk_component_body(
    root,
    source,
    &mut jsx_tags,
    &mut component_props,
    &mut hook_calls,
    false,
  );
  ComponentFacts {
    name: name.to_owned(),
    line: line_number(root.start_position().row),
    jsx_tags,
    component_props,
    hook_calls,
  }
}

fn walk_component_body(
  node: TsNode,
  source: &str,
  jsx_tags: &mut Vec<(String, bool, u32)>,
  component_props: &mut Vec<(String, u32)>,
  hook_calls: &mut Vec<(String, u32)>,
  skip_nested: bool,
) {
  if skip_nested && is_nested_symbol_root(node, source) {
    return;
  }

  match node.kind() {
    "jsx_self_closing_element" | "jsx_opening_element" => {
      if let Some(tag) = jsx_tag_name(node, source) {
        if is_pascal_case(&tag) {
          let line = line_number(node.start_position().row);
          jsx_tags.push((tag, is_conditional_jsx(node), line));
          if let Some(ident) = jsx_component_prop_ident(node, source) {
            component_props.push((ident, line));
          }
        }
      }
    }
    "call_expression" => {
      if let Some(callee) = call_identifier(node, source) {
        if is_custom_hook(&callee) {
          hook_calls.push((callee, line_number(node.start_position().row)));
        }
      }
    }
    _ => {}
  }

  for i in 0..node.named_child_count() {
    walk_component_body(
      node.named_child(i).unwrap(),
      source,
      jsx_tags,
      component_props,
      hook_calls,
      true,
    );
  }
}

fn is_nested_symbol_root(node: TsNode, source: &str) -> bool {
  match node.kind() {
    "function_declaration" | "generator_function_declaration" | "class_declaration" => {
      field_name(node, source, "name").is_some_and(|n| is_pascal_case(&n) || is_custom_hook(&n))
    }
    _ => false,
  }
}

fn emit_graph(files: &[FileFacts]) -> ExtractResult {
  let mut nodes = Vec::new();
  let mut edges = Vec::new();

  let mut components_by_path_name: HashMap<(String, String), String> = HashMap::new();
  let mut components_by_name: HashMap<String, Vec<String>> = HashMap::new();
  let mut components_in_file: HashMap<String, Vec<(String, String)>> = HashMap::new();
  let mut hooks_by_path_name: HashMap<(String, String), String> = HashMap::new();
  let mut hooks_by_name: HashMap<String, Vec<String>> = HashMap::new();

  for file in files {
    let fid = file_id(&file.file_path);
    let file_name = file
      .file_path
      .rsplit('/')
      .next()
      .unwrap_or(&file.file_path)
      .to_owned();

    for component in &file.components {
      let id = component_id(&file.file_path, &component.name);
      push_node(
        &mut nodes,
        Node {
          id: id.clone(),
          kind: "component".to_owned(),
          name: Some(component.name.clone()),
          path: Some(file.file_path.clone()),
          line: Some(component.line),
        },
      );
      ensure_file_node(&mut nodes, &fid, &file_name, &file.file_path);
      push_edge(
        &mut edges,
        Edge::new(fid.clone(), id.clone(), "DEFINES", DEFINES_CONFIDENCE),
      );
      components_by_path_name.insert((file.file_path.clone(), component.name.clone()), id.clone());
      components_by_name
        .entry(component.name.clone())
        .or_default()
        .push(id.clone());
      components_in_file
        .entry(file.file_path.clone())
        .or_default()
        .push((component.name.clone(), id));
    }

    for (hook_name, line) in &file.hooks {
      let id = hook_id(&file.file_path, hook_name);
      push_node(
        &mut nodes,
        Node {
          id: id.clone(),
          kind: "hook".to_owned(),
          name: Some(hook_name.clone()),
          path: Some(file.file_path.clone()),
          line: Some(*line),
        },
      );
      ensure_file_node(&mut nodes, &fid, &file_name, &file.file_path);
      push_edge(
        &mut edges,
        Edge::new(fid.clone(), id.clone(), "DEFINES", DEFINES_CONFIDENCE),
      );
      hooks_by_path_name.insert((file.file_path.clone(), hook_name.clone()), id.clone());
      hooks_by_name.entry(hook_name.clone()).or_default().push(id);
    }
  }

  for file in files {
    for component in &file.components {
      let src = component_id(&file.file_path, &component.name);
      for (tag, conditional, line) in &component.jsx_tags {
        let Some(dst) = resolve_render_target(
          tag,
          file,
          &components_by_path_name,
          &components_by_name,
          &components_in_file,
        ) else {
          continue;
        };
        if dst == src {
          continue;
        }
        let confidence = if *conditional {
          RENDERS_CONDITIONAL
        } else {
          RENDERS_EXPLICIT
        };
        push_edge(
          &mut edges,
          Edge::new(src.clone(), dst, "RENDERS", confidence).observed(&file.file_path, *line),
        );
      }
      for (prop_name, line) in &component.component_props {
        let Some(dst) = resolve_render_target(
          prop_name,
          file,
          &components_by_path_name,
          &components_by_name,
          &components_in_file,
        ) else {
          continue;
        };
        if dst == src {
          continue;
        }
        push_edge(
          &mut edges,
          Edge::new(src.clone(), dst, "RENDERS", RENDERS_EXPLICIT).observed(&file.file_path, *line),
        );
      }
      for (hook_name, line) in &component.hook_calls {
        let Some(dst) = resolve_symbol(
          hook_name,
          &file.file_path,
          &file.imports,
          &file.package_bindings,
          &hooks_by_path_name,
          &hooks_by_name,
        ) else {
          continue;
        };
        push_edge(
          &mut edges,
          Edge::new(src.clone(), dst, "USES_HOOK", USES_HOOK_CONFIDENCE)
            .observed(&file.file_path, *line),
        );
      }
    }
  }

  ExtractResult { nodes, edges }
}

fn resolve_render_target(
  name: &str,
  file: &FileFacts,
  by_path_name: &HashMap<(String, String), String>,
  by_name: &HashMap<String, Vec<String>>,
  components_in_file: &HashMap<String, Vec<(String, String)>>,
) -> Option<String> {
  if let Some(id) = resolve_symbol(
    name,
    &file.file_path,
    &file.imports,
    &file.package_bindings,
    by_path_name,
    by_name,
  ) {
    return Some(id);
  }
  let target_file = file.lazy_bindings.get(name)?;
  unique_component_in_module(target_file, components_in_file)
}

fn unique_component_in_module(
  file_path: &str,
  components_in_file: &HashMap<String, Vec<(String, String)>>,
) -> Option<String> {
  let comps = components_in_file.get(file_path)?;
  if comps.len() == 1 {
    return Some(comps[0].1.clone());
  }
  let stem = file_stem(file_path);
  let matches: Vec<&(String, String)> = comps.iter().filter(|(n, _)| n == &stem).collect();
  if matches.len() == 1 {
    Some(matches[0].1.clone())
  } else {
    None
  }
}

fn file_stem(file_path: &str) -> String {
  let basename = file_path.rsplit('/').next().unwrap_or(file_path);
  strip_ts_extension(basename)
}

fn resolve_symbol(
  name: &str,
  file_path: &str,
  imports: &HashMap<String, (String, String)>,
  package_bindings: &HashSet<String>,
  by_path_name: &HashMap<(String, String), String>,
  by_name: &HashMap<String, Vec<String>>,
) -> Option<String> {
  if let Some(id) = by_path_name.get(&(file_path.to_owned(), name.to_owned())) {
    return Some(id.clone());
  }
  if let Some((target_file, original)) = imports.get(name) {
    if let Some(id) = by_path_name.get(&(target_file.clone(), original.clone())) {
      return Some(id.clone());
    }
    if let Some(id) = by_path_name.get(&(target_file.clone(), name.to_owned())) {
      return Some(id.clone());
    }
  }
  if package_bindings.contains(name) {
    return None;
  }
  let matches = by_name.get(name)?;
  if matches.len() == 1 {
    Some(matches[0].clone())
  } else {
    None
  }
}

fn collect_imports(
  node: TsNode,
  source: &str,
  file_path: &str,
  indexed: &[String],
  imports: &mut HashMap<String, (String, String)>,
  package_bindings: &mut HashSet<String>,
  react_lazy_names: &mut HashSet<String>,
) {
  if node.kind() == "import_statement" {
    if let Some(specifier) = import_source(node, source) {
      if specifier == "react" {
        collect_react_lazy_names(node, source, react_lazy_names);
      }
      if let Some(module) = resolve_relative_module(file_path, &specifier) {
        if let Some(target) = resolve_module_file(&module, indexed) {
          collect_import_bindings(node, source, &target, imports);
        }
      } else if is_package_specifier(&specifier) {
        collect_import_local_names(node, source, package_bindings);
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_imports(
      node.named_child(i).unwrap(),
      source,
      file_path,
      indexed,
      imports,
      package_bindings,
      react_lazy_names,
    );
  }
}

fn collect_react_lazy_names(node: TsNode, source: &str, names: &mut HashSet<String>) {
  if node.kind() == "import_specifier" {
    let Some(exported) = node
      .child_by_field_name("name")
      .map(|n| node_text(n, source))
    else {
      return;
    };
    if exported != "lazy" {
      return;
    }
    let local = node
      .child_by_field_name("alias")
      .map(|n| node_text(n, source))
      .unwrap_or_else(|| exported);
    names.insert(local);
    return;
  }
  for i in 0..node.named_child_count() {
    collect_react_lazy_names(node.named_child(i).unwrap(), source, names);
  }
}

fn collect_lazy_bindings(
  node: TsNode,
  source: &str,
  file_path: &str,
  indexed: &[String],
  react_lazy_names: &HashSet<String>,
  bindings: &mut HashMap<String, String>,
) {
  if node.kind() == "variable_declarator" {
    if let Some(name_node) = node.child_by_field_name("name") {
      if name_node.kind() == "identifier" {
        if let Some(value) = node.child_by_field_name("value") {
          if let Some(target) =
            lazy_target_file(value, source, file_path, indexed, react_lazy_names)
          {
            bindings.insert(node_text(name_node, source), target);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    collect_lazy_bindings(
      node.named_child(i).unwrap(),
      source,
      file_path,
      indexed,
      react_lazy_names,
      bindings,
    );
  }
}

fn lazy_target_file(
  value: TsNode,
  source: &str,
  file_path: &str,
  indexed: &[String],
  react_lazy_names: &HashSet<String>,
) -> Option<String> {
  if value.kind() != "call_expression" {
    return None;
  }
  let function = value.child_by_field_name("function")?;
  if !is_react_lazy_callee(function, source, react_lazy_names) {
    return None;
  }
  let specifier = dynamic_import_specifier(value, source)?;
  let module = resolve_relative_module(file_path, &specifier)?;
  resolve_module_file(&module, indexed)
}

fn is_react_lazy_callee(
  function: TsNode,
  source: &str,
  react_lazy_names: &HashSet<String>,
) -> bool {
  match function.kind() {
    "identifier" => {
      let name = node_text(function, source);
      name == "lazy" || react_lazy_names.contains(&name)
    }
    "member_expression" => {
      let Some(object) = function.child_by_field_name("object") else {
        return false;
      };
      let Some(property) = function.child_by_field_name("property") else {
        return false;
      };
      object.kind() == "identifier"
        && node_text(object, source) == "React"
        && node_text(property, source) == "lazy"
    }
    _ => false,
  }
}

fn dynamic_import_specifier(node: TsNode, source: &str) -> Option<String> {
  if node.kind() == "call_expression" {
    if let Some(function) = node.child_by_field_name("function") {
      if function.kind() == "import" {
        if let Some(args) = node.child_by_field_name("arguments") {
          for i in 0..args.named_child_count() {
            let arg = args.named_child(i).unwrap();
            if let Some(s) = string_literal_text(arg, source) {
              return Some(s);
            }
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(s) = dynamic_import_specifier(node.named_child(i).unwrap(), source) {
      return Some(s);
    }
  }
  None
}

fn import_source(node: TsNode, source: &str) -> Option<String> {
  let src = node.child_by_field_name("source")?;
  string_literal_text(src, source)
}

fn collect_import_local_names(node: TsNode, source: &str, names: &mut HashSet<String>) {
  match node.kind() {
    "import_specifier" => {
      let Some(exported) = node
        .child_by_field_name("name")
        .map(|n| node_text(n, source))
      else {
        return;
      };
      let local = node
        .child_by_field_name("alias")
        .map(|n| node_text(n, source))
        .unwrap_or(exported);
      names.insert(local);
    }
    "identifier" => {
      if node.parent().is_some_and(|p| p.kind() == "import_clause") {
        names.insert(node_text(node, source));
      }
    }
    _ => {
      for i in 0..node.named_child_count() {
        collect_import_local_names(node.named_child(i).unwrap(), source, names);
      }
    }
  }
}

fn collect_import_bindings(
  node: TsNode,
  source: &str,
  target_file: &str,
  imports: &mut HashMap<String, (String, String)>,
) {
  match node.kind() {
    "import_specifier" => {
      let Some(exported) = node
        .child_by_field_name("name")
        .map(|n| node_text(n, source))
      else {
        return;
      };
      let local = node
        .child_by_field_name("alias")
        .map(|n| node_text(n, source))
        .unwrap_or_else(|| exported.clone());
      imports.insert(local, (target_file.to_owned(), exported));
    }
    "identifier" => {
      if node.parent().is_some_and(|p| p.kind() == "import_clause") {
        let local = node_text(node, source);
        imports.insert(local.clone(), (target_file.to_owned(), local));
      }
    }
    _ => {
      for i in 0..node.named_child_count() {
        collect_import_bindings(node.named_child(i).unwrap(), source, target_file, imports);
      }
    }
  }
}

fn contains_jsx(node: TsNode) -> bool {
  if matches!(
    node.kind(),
    "jsx_element" | "jsx_self_closing_element" | "jsx_fragment"
  ) {
    return true;
  }
  for i in 0..node.named_child_count() {
    if contains_jsx(node.named_child(i).unwrap()) {
      return true;
    }
  }
  false
}

fn jsx_tag_name(node: TsNode, source: &str) -> Option<String> {
  let name = node.child_by_field_name("name")?;
  match name.kind() {
    "identifier" | "jsx_identifier" => Some(node_text(name, source)),
    _ => None,
  }
}

fn jsx_component_prop_ident(element: TsNode, source: &str) -> Option<String> {
  for i in 0..element.named_child_count() {
    let child = element.named_child(i).unwrap();
    if child.kind() != "jsx_attribute" {
      continue;
    }
    let Some(name_node) = child.named_child(0) else {
      continue;
    };
    if !matches!(
      name_node.kind(),
      "property_identifier" | "jsx_identifier" | "identifier"
    ) {
      continue;
    }
    if node_text(name_node, source) != "component" {
      continue;
    }
    let value = child.named_child(1)?;
    let ident = match value.kind() {
      "jsx_expression" => {
        if value.named_child_count() != 1 {
          return None;
        }
        let inner = value.named_child(0)?;
        if inner.kind() != "identifier" {
          return None;
        }
        node_text(inner, source)
      }
      "identifier" => node_text(value, source),
      _ => return None,
    };
    if is_pascal_case(&ident) {
      return Some(ident);
    }
    return None;
  }
  None
}

fn is_conditional_jsx(node: TsNode) -> bool {
  let mut current = node.parent();
  while let Some(parent) = current {
    match parent.kind() {
      "function_declaration"
      | "generator_function_declaration"
      | "arrow_function"
      | "function"
      | "function_expression"
      | "method_definition"
      | "class_declaration"
      | "program" => return false,
      "ternary_expression" => return true,
      "binary_expression" => {
        if binary_is_logic(parent) {
          return true;
        }
      }
      _ => {}
    }
    current = parent.parent();
  }
  false
}

fn binary_is_logic(node: TsNode) -> bool {
  for i in 0..node.child_count() {
    let child = node.child(i).unwrap();
    if matches!(child.kind(), "&&" | "||") {
      return true;
    }
  }
  false
}

fn call_identifier(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  if function.kind() == "identifier" {
    Some(node_text(function, source))
  } else {
    None
  }
}

fn class_extends_component(class: TsNode, source: &str) -> bool {
  for i in 0..class.named_child_count() {
    let child = class.named_child(i).unwrap();
    if child.kind() != "class_heritage" {
      continue;
    }
    let text = node_text(child, source);
    return text.contains("Component") || text.contains("PureComponent");
  }
  false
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

fn is_pascal_case(name: &str) -> bool {
  name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn is_custom_hook(name: &str) -> bool {
  if BUILTIN_HOOKS.contains(&name) {
    return false;
  }
  let rest = match name.strip_prefix("use") {
    Some(rest) if !rest.is_empty() => rest,
    _ => return false,
  };
  rest.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn field_name(node: TsNode, source: &str, field: &str) -> Option<String> {
  node
    .child_by_field_name(field)
    .map(|n| node_text(n, source))
}

fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "string" {
    return None;
  }
  let s = node_text(node, source);
  let s = s.trim();
  if s.len() >= 2 {
    let bytes = s.as_bytes();
    if (bytes[0] == b'"' && bytes[s.len() - 1] == b'"')
      || (bytes[0] == b'\'' && bytes[s.len() - 1] == b'\'')
    {
      return Some(s[1..s.len() - 1].to_owned());
    }
  }
  Some(s.to_owned())
}

fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

fn ensure_file_node(nodes: &mut Vec<Node>, id: &str, name: &str, path: &str) {
  push_node(
    nodes,
    Node {
      id: id.to_owned(),
      kind: "file".to_owned(),
      name: Some(name.to_owned()),
      path: Some(path.to_owned()),

      line: None,
    },
  );
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
  if !nodes.iter().any(|n| n.id == node.id) {
    nodes.push(node);
  }
}

fn push_edge(edges: &mut Vec<Edge>, edge: Edge) {
  if let Some(existing) = edges
    .iter_mut()
    .find(|e| e.src == edge.src && e.dst == edge.dst && e.kind == edge.kind)
  {
    if edge.confidence > existing.confidence {
      existing.confidence = edge.confidence;
    }
    return;
  }
  edges.push(edge);
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;
  use std::sync::atomic::{AtomicU64, Ordering};

  fn extract_files(files: &[(&str, &str)]) -> ExtractResult {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-react-extract-{}-{}-{}",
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
    let ctx = ExtractContext::new(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
    );
    let result = ReactComponentsExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  fn has_node(result: &ExtractResult, id: &str) -> bool {
    result.nodes.iter().any(|n| n.id == id)
  }

  fn edge<'a>(result: &'a ExtractResult, src: &str, dst: &str, kind: &str) -> Option<&'a Edge> {
    result
      .edges
      .iter()
      .find(|e| e.src == src && e.dst == dst && e.kind == kind)
  }

  #[test]
  fn function_component_with_jsx() {
    let result = extract_files(&[(
      "src/UserCard.tsx",
      "export function UserCard() { return <div>card</div> }\n",
    )]);
    assert!(has_node(&result, "component:src/UserCard.tsx#UserCard"));
  }

  #[test]
  fn const_arrow_component() {
    let result = extract_files(&[(
      "src/UserCard.tsx",
      "export const UserCard = () => <div>card</div>\n",
    )]);
    assert!(has_node(&result, "component:src/UserCard.tsx#UserCard"));
  }

  #[test]
  fn class_extends_component() {
    let result = extract_files(&[(
      "src/UserCard.tsx",
      "export class UserCard extends Component { render() { return null } }\n",
    )]);
    assert!(has_node(&result, "component:src/UserCard.tsx#UserCard"));
  }

  #[test]
  fn renders_same_file() {
    let source = r#"
export function UserCard() { return <div /> }
export function RegisterForm() { return <UserCard /> }
"#;
    let result = extract_files(&[("src/App.tsx", source)]);
    let e = edge(
      &result,
      "component:src/App.tsx#RegisterForm",
      "component:src/App.tsx#UserCard",
      "RENDERS",
    )
    .unwrap();
    assert!(e.confidence >= 0.85);
  }

  #[test]
  fn renders_relative_import() {
    let result = extract_files(&[
      (
        "src/UserCard.tsx",
        "export function UserCard() { return <div /> }\n",
      ),
      (
        "src/RegisterForm.tsx",
        "import { UserCard } from './UserCard'\nexport function RegisterForm() { return <UserCard /> }\n",
      ),
    ]);
    assert!(edge(
      &result,
      "component:src/RegisterForm.tsx#RegisterForm",
      "component:src/UserCard.tsx#UserCard",
      "RENDERS",
    )
    .is_some());
  }

  #[test]
  fn skips_package_import_unique_name() {
    let result = extract_files(&[
      (
        "apps/vite/root.tsx",
        "export function ErrorBoundary() { return <div /> }\n",
      ),
      (
        "apps/next/layout.tsx",
        "import { ErrorBoundary } from 'react-error-boundary'\nexport function Layout() { return <ErrorBoundary><div /></ErrorBoundary> }\n",
      ),
    ]);
    assert!(has_node(
      &result,
      "component:apps/vite/root.tsx#ErrorBoundary",
    ));
    assert!(edge(
      &result,
      "component:apps/next/layout.tsx#Layout",
      "component:apps/vite/root.tsx#ErrorBoundary",
      "RENDERS",
    )
    .is_none());
  }

  #[test]
  fn unique_name_without_package_import_still_renders() {
    let result = extract_files(&[
      (
        "src/UserCard.tsx",
        "export function UserCard() { return <div /> }\n",
      ),
      (
        "src/App.tsx",
        "export function App() { return <UserCard /> }\n",
      ),
    ]);
    assert!(edge(
      &result,
      "component:src/App.tsx#App",
      "component:src/UserCard.tsx#UserCard",
      "RENDERS",
    )
    .is_some());
  }

  #[test]
  fn skips_html_div() {
    let result = extract_files(&[(
      "src/UserCard.tsx",
      "export function UserCard() { return <div>card</div> }\n",
    )]);
    assert!(result.edges.iter().all(|e| e.kind != "RENDERS"));
  }

  #[test]
  fn conditional_and_lower_confidence() {
    let source = r#"
export function UserCard() { return <div /> }
export function RegisterForm({ show }) { return show && <UserCard /> }
"#;
    let result = extract_files(&[("src/App.tsx", source)]);
    let e = edge(
      &result,
      "component:src/App.tsx#RegisterForm",
      "component:src/App.tsx#UserCard",
      "RENDERS",
    )
    .unwrap();
    assert!((e.confidence - 0.70).abs() < 0.001);
  }

  #[test]
  fn custom_hook_and_uses_hook() {
    let result = extract_files(&[
      ("src/useAuth.ts", "export function useAuth() { return null }\n"),
      (
        "src/RegisterForm.tsx",
        "import { useAuth } from './useAuth'\nexport function RegisterForm() { useAuth(); return <div /> }\n",
      ),
    ]);
    assert!(has_node(&result, "hook:src/useAuth.ts#useAuth"));
    assert!(edge(
      &result,
      "component:src/RegisterForm.tsx#RegisterForm",
      "hook:src/useAuth.ts#useAuth",
      "USES_HOOK",
    )
    .is_some());
  }

  #[test]
  fn skips_use_state() {
    let result = extract_files(&[(
      "src/RegisterForm.tsx",
      "export function RegisterForm() { useState(0); return <div /> }\n",
    )]);
    assert!(result.nodes.iter().all(|n| n.kind != "hook"));
    assert!(result.edges.iter().all(|e| e.kind != "USES_HOOK"));
  }

  #[test]
  fn component_prop_renders() {
    let source = r#"
export function UserCard() { return <div /> }
export function RegisterForm() { return <Route component={UserCard} /> }
"#;
    let result = extract_files(&[("src/App.tsx", source)]);
    let e = edge(
      &result,
      "component:src/App.tsx#RegisterForm",
      "component:src/App.tsx#UserCard",
      "RENDERS",
    )
    .unwrap();
    assert!((e.confidence - 0.85).abs() < 0.001);
  }

  #[test]
  fn skips_lowercase_component_prop() {
    let source = r#"
export function UserCard() { return <div /> }
export function RegisterForm() { return <Route component={userCard} /> }
"#;
    let result = extract_files(&[("src/App.tsx", source)]);
    assert!(edge(
      &result,
      "component:src/App.tsx#RegisterForm",
      "component:src/App.tsx#UserCard",
      "RENDERS",
    )
    .is_none());
  }

  #[test]
  fn skips_string_component_prop() {
    let source = r#"
export function UserCard() { return <div /> }
export function RegisterForm() { return <Route component="UserCard" /> }
"#;
    let result = extract_files(&[("src/App.tsx", source)]);
    assert!(edge(
      &result,
      "component:src/App.tsx#RegisterForm",
      "component:src/App.tsx#UserCard",
      "RENDERS",
    )
    .is_none());
  }

  #[test]
  fn react_lazy_jsx_renders() {
    let result = extract_files(&[
      (
        "src/UserCard.tsx",
        "export function UserCard() { return <div /> }\n",
      ),
      (
        "src/App.tsx",
        "const Card = React.lazy(() => import('./UserCard'))\nexport function App() { return <Card /> }\n",
      ),
    ]);
    let e = edge(
      &result,
      "component:src/App.tsx#App",
      "component:src/UserCard.tsx#UserCard",
      "RENDERS",
    )
    .unwrap();
    assert!((e.confidence - 0.85).abs() < 0.001);
  }

  #[test]
  fn react_lazy_from_react_import_renders() {
    let result = extract_files(&[
      (
        "src/UserCard.tsx",
        "export function UserCard() { return <div /> }\n",
      ),
      (
        "src/App.tsx",
        "import { lazy } from 'react'\nconst Card = lazy(() => import('./UserCard'))\nexport function App() { return <Card /> }\n",
      ),
    ]);
    assert!(edge(
      &result,
      "component:src/App.tsx#App",
      "component:src/UserCard.tsx#UserCard",
      "RENDERS",
    )
    .is_some());
  }

  #[test]
  fn skips_react_lazy_missing_module() {
    let result = extract_files(&[(
      "src/App.tsx",
      "const Card = React.lazy(() => import('./missing'))\nexport function App() { return <Card /> }\n",
    )]);
    assert!(result.edges.iter().all(|e| e.kind != "RENDERS"));
  }

  #[test]
  fn skips_hoc_without_jsx_or_component_prop() {
    let source = r#"
export function UserCard() { return <div /> }
export function RegisterForm() { const Wrapped = withAuth(UserCard); return <div /> }
"#;
    let result = extract_files(&[("src/App.tsx", source)]);
    assert!(has_node(&result, "component:src/App.tsx#RegisterForm"));
    assert!(edge(
      &result,
      "component:src/App.tsx#RegisterForm",
      "component:src/App.tsx#UserCard",
      "RENDERS",
    )
    .is_none());
  }

  #[test]
  fn react_lazy_used_as_component_prop() {
    let result = extract_files(&[
      (
        "src/UserCard.tsx",
        "export function UserCard() { return <div /> }\n",
      ),
      (
        "src/App.tsx",
        "const Card = React.lazy(() => import('./UserCard'))\nexport function App() { return <Route component={Card} /> }\n",
      ),
    ]);
    assert!(edge(
      &result,
      "component:src/App.tsx#App",
      "component:src/UserCard.tsx#UserCard",
      "RENDERS",
    )
    .is_some());
  }

  #[test]
  fn pascal_case_without_jsx_is_not_component() {
    let result = extract_files(&[(
      "src/UserService.ts",
      "export function UserService() { return 1 }\n",
    )]);
    assert!(result.nodes.iter().all(|n| n.kind != "component"));
  }
}
