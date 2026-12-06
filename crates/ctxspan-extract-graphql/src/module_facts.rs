//! Static per-file facts the graphql-js extractor needs: imports, enum/const
//! lookup tables, GraphQL type names, default exports, re-exports and barrels.
//!
//! Everything here is owned data (no `TsNode` escapes) so that passes can run
//! independently of the tree lifetime and in any file order.

use std::collections::{HashMap, HashSet};

use ctxspan_core::line_number;
use tree_sitter::Node as TsNode;

/// Mixins that return `{<namespace>: <GraphQLObjectType>}`. Helper spreads
/// (`queryArgumentsMixin`, `timestampsMixin`, `linksMixin`, …) are not schema
/// mixins and never create a namespace.
pub(crate) const SCHEMA_MIXINS: &[&str] = &["queryMixin", "mutationsMixin"];

pub(crate) const DEFAULT_IMPORT: &str = "default";

#[derive(Debug, Clone)]
pub(crate) struct ImportBinding {
  /// Module specifier as written (`'./dict'`).
  pub spec: String,
  /// Name the target module exposes (`default`, `*`, or a named export).
  pub name: String,
  pub is_default: bool,
}

/// A local symbol that may name a GraphQL type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TypeDecl {
  /// `const X = new CustomGraphQLObjectType({name: 'Account'})`.
  ObjectType(String),
  /// `const X = factory('Order', …)` where the factory guard held.
  Factory(String),
  /// `const X = Y` — resolved through imports/declarations on demand.
  Alias(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum ExportKind {
  #[default]
  Other,
  /// `module.exports = {…}` / `export default {…}`.
  Object,
  /// `export default queryMixin(…)`.
  Mixin,
  /// `module.exports = factory('Order', …)` where the factory guard held.
  TypeName(String),
  /// `module.exports = Type` / `export default Type`.
  Alias(String),
  /// `module.exports = require('./x')`.
  Barrel(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reexport {
  /// Name the target module exposes (`*` for `export * from`).
  pub imported: String,
  /// Name this module exposes (differs from `imported` for `as` aliases).
  pub local: String,
  pub spec: String,
}

/// A GraphQL object-type definition, as far as P-38 needs it: which service
/// backs the generated CRUD fields and which model it maps to.
///
/// Collected from `new *ObjectType({ … })` / a guarded factory call (T6′). It is
/// an owned descriptor: the P-38 pass never touches a tree-sitter node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TypeShape {
  /// `new CustomGraphQLObjectType({ name, fields, service: <Ident> })`.
  Object { service: Option<String>, line: u32 },
  /// `factory('<ProvenName>', <ModelArg>, …)` with a provable type factory.
  Factory {
    callee: String,
    model_arg: Option<String>,
    type_name: String,
    line: u32,
  },
}

/// How a service class proved its model. Confidence depends on the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelForm {
  /// `super('<Lit>', …)` — first constructor statement.
  SuperLiteral,
  /// `super(<Model>.modelName, …)` resolved to a model module literal.
  ModelModelName,
  /// `this._model = mongoose.model('<Lit>')`.
  ThisModelLiteral,
}

impl ModelForm {
  /// `READS`/`WRITES` confidence of the service → collection edge.
  pub(crate) fn confidence(self) -> f32 {
    match self {
      ModelForm::SuperLiteral | ModelForm::ThisModelLiteral => 0.85,
      ModelForm::ModelModelName => 0.75,
    }
  }
}

/// A service class with a proven model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClassModel {
  pub model: String,
  pub form: ModelForm,
  pub line: u32,
}

/// A top-level function, as far as type-name inference needs it.
#[derive(Debug, Clone)]
pub(crate) struct FnDef {
  /// First plain identifier parameter; `None` when destructured or absent.
  pub param: Option<String>,
  /// The body constructs `new *ObjectType({ name: <param> })`.
  pub direct: bool,
  /// A same-file callee that receives `param` as its first argument.
  pub delegate: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct FileFacts {
  pub imports: HashMap<String, ImportBinding>,
  /// table name → key → string value (TS enums and frozen const objects).
  pub tables: HashMap<String, HashMap<String, String>>,
  /// `const KEY = 'value'`.
  pub consts: HashMap<String, String>,
  pub fn_defs: HashMap<String, FnDef>,
  pub type_decls: HashMap<String, TypeDecl>,
  /// Local GraphQL type symbols → service/factory descriptor (P-38).
  pub type_shapes: HashMap<String, TypeShape>,
  /// The default export, when it is an object type or a proven factory call.
  pub default_shape: Option<TypeShape>,
  /// Service classes of this file with a proven model.
  pub class_models: HashMap<String, ClassModel>,
  /// `const X = mongoose.model('X')` / `createModelWithPlugins('X', …)`.
  pub model_bindings: HashMap<String, String>,
  /// The literal model name this module exports (`module.exports = createModelWithPlugins('Order')`).
  pub model_literal: Option<String>,
  pub export: ExportKind,
  pub reexports: Vec<Reexport>,
  /// `module.exports = require('./x')`.
  pub barrel: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ParsedFacts {
  pub files: HashMap<String, FileFacts>,
  indexed_files: HashSet<String>,
}

impl ParsedFacts {
  pub(crate) fn build(
    parsed: &[(String, String, tree_sitter::Tree)],
    indexed_files: &HashSet<String>,
  ) -> Self {
    let mut facts = Self {
      files: HashMap::new(),
      indexed_files: indexed_files.clone(),
    };
    // Pass 1: facts that only need the file itself.
    for (file, source, tree) in parsed {
      if is_test_path(file) {
        continue;
      }
      let root = tree.root_node();
      let mut file_facts = FileFacts::default();
      collect_imports(root, source, &mut file_facts);
      collect_tables(root, source, &mut file_facts);
      collect_fn_defs(root, source, &mut file_facts.fn_defs);
      collect_model_bindings(root, source, &mut file_facts);
      facts.files.insert(file.clone(), file_facts);
    }
    // Pass 2: type declarations and exports may resolve a factory that lives in
    // another module, so they run after every file's imports/functions are in.
    for (file, source, tree) in parsed {
      if is_test_path(file) || !facts.files.contains_key(file) {
        continue;
      }
      let root = tree.root_node();
      let (type_decls, type_shapes) = collect_type_decls(root, source, &facts, file);
      let mut exports = FileFacts::default();
      collect_exports(root, source, &facts, file, &mut exports);
      let class_models = collect_class_models(root, source, &facts, file);
      if let Some(file_facts) = facts.files.get_mut(file) {
        file_facts.type_decls = type_decls;
        file_facts.type_shapes = type_shapes;
        file_facts.export = exports.export;
        file_facts.reexports = exports.reexports;
        file_facts.barrel = exports.barrel;
        file_facts.default_shape = exports.default_shape;
        file_facts.class_models = class_models;
        if file_facts.model_literal.is_none() {
          file_facts.model_literal = exports.model_literal;
        }
      }
    }
    facts
  }

  pub(crate) fn file(&self, file: &str) -> Option<&FileFacts> {
    self.files.get(file)
  }

  pub(crate) fn resolve_spec(&self, from_file: &str, spec: &str) -> Option<String> {
    resolve_relative_file(from_file, spec, &self.indexed_files)
  }

  /// P-38 rule 5: the literal model name behind a factory's model argument.
  pub(crate) fn resolve_model_literal(&self, file: &str, symbol: &str) -> Option<String> {
    resolve_model_literal(self, file, symbol, 0)
  }

  /// T3: a guarded factory call in a `type:` position.
  pub(crate) fn inline_factory_type_name(
    &self,
    file: &str,
    call: TsNode,
    source: &str,
  ) -> Option<String> {
    factory_type_name(self, file, call, source)
  }

  /// T4/T5/T6′: the GraphQL type name behind a local symbol, following imports,
  /// re-exports and barrels (visited set, depth ≤ 3).
  pub(crate) fn resolve_type_name(&self, file: &str, symbol: &str) -> Option<String> {
    let mut visited = HashSet::new();
    self.resolve_type_name_inner(file, symbol, &mut visited, 0)
  }

  fn resolve_type_name_inner(
    &self,
    file: &str,
    symbol: &str,
    visited: &mut HashSet<(String, String)>,
    depth: usize,
  ) -> Option<String> {
    if depth > 3 || symbol.is_empty() {
      return None;
    }
    if !visited.insert((file.to_owned(), symbol.to_owned())) {
      return None;
    }
    let facts = self.file(file);
    // T4: a declaration in this file.
    if let Some(decl) = facts.and_then(|f| f.type_decls.get(symbol)) {
      match decl {
        TypeDecl::ObjectType(name) | TypeDecl::Factory(name) => return Some(name.clone()),
        TypeDecl::Alias(other) => {
          if let Some(name) = self.resolve_type_name_inner(file, other, visited, depth + 1) {
            return Some(name);
          }
        }
      }
    }
    // T5: a re-exported symbol (`export * from './query'`, `export {A} from`).
    for reexport in facts.map(|f| f.reexports.as_slice()).unwrap_or(&[]) {
      let Some(target) = self.resolve_spec(file, &reexport.spec) else {
        continue;
      };
      let found = if reexport.imported == "*" {
        self.resolve_type_name_inner(&target, symbol, visited, depth + 1)
      } else if reexport.local == symbol {
        self.resolve_type_name_inner(&target, &reexport.imported, visited, depth + 1)
      } else {
        None
      };
      if found.is_some() {
        return found;
      }
    }
    // T5: an imported symbol.
    if let Some(binding) = facts.and_then(|f| f.imports.get(symbol)) {
      let target = resolve_relative_file(file, &binding.spec, &self.indexed_files)?;
      if binding.is_default {
        // CJS modules often name the export after the binding.
        if let Some(name) = self.resolve_type_name_inner(&target, symbol, visited, depth + 1) {
          return Some(name);
        }
        return self.resolve_from_export(&target, visited, depth + 1);
      }
      if let Some(name) = self.resolve_type_name_inner(&target, &binding.name, visited, depth + 1) {
        return Some(name);
      }
      return self.resolve_from_export(&target, visited, depth + 1);
    }
    None
  }

  fn resolve_from_export(
    &self,
    file: &str,
    visited: &mut HashSet<(String, String)>,
    depth: usize,
  ) -> Option<String> {
    if depth > 3 || !visited.insert((file.to_owned(), String::new())) {
      return None;
    }
    let facts = self.file(file)?;
    match &facts.export {
      ExportKind::TypeName(name) => Some(name.clone()),
      ExportKind::Alias(symbol) => self.resolve_type_name_inner(file, symbol, visited, depth + 1),
      ExportKind::Barrel(spec) => {
        let target = resolve_relative_file(file, spec, &self.indexed_files)?;
        self.resolve_from_export(&target, visited, depth + 1)
      }
      _ => None,
    }
  }

  /// S1–S5 of the guarded factory rule (T6′): the type name of `C('Lit', …)` is
  /// only used when `C` resolves to a function whose first parameter provably
  /// flows into the `name:` of a GraphQL object-type constructor.
  fn factory_type_name(&self, file: &str, callee: &str, literal: &str) -> Option<String> {
    if self.factory_is_proven(file, callee) {
      Some(literal.to_owned())
    } else {
      None
    }
  }

  fn factory_is_proven(&self, file: &str, callee: &str) -> bool {
    let Some((def, def_file)) = self.resolve_fn_def(file, callee) else {
      return false;
    };
    if def.param.is_none() {
      return false;
    }
    if def.direct {
      return true;
    }
    // S4′: one hop, inside the definition's own file.
    let Some(delegate) = def.delegate.as_deref() else {
      return false;
    };
    self
      .file(&def_file)
      .and_then(|facts| facts.fn_defs.get(delegate))
      .map(|inner| inner.param.is_some() && inner.direct)
      .unwrap_or(false)
  }

  fn resolve_fn_def(&self, file: &str, callee: &str) -> Option<(&FnDef, String)> {
    let facts = self.file(file)?;
    if let Some(def) = facts.fn_defs.get(callee) {
      return Some((def, file.to_owned()));
    }
    let binding = facts.imports.get(callee)?;
    if binding.is_default {
      let target = resolve_relative_file(file, &binding.spec, &self.indexed_files)?;
      let target_facts = self.file(&target)?;
      // `import X from './m'` where `m` exports `X` by name.
      if let Some(def) = target_facts.fn_defs.get(callee) {
        return Some((def, target));
      }
      if let ExportKind::Alias(symbol) = &target_facts.export {
        return target_facts
          .fn_defs
          .get(symbol)
          .map(|def| (def, target.clone()));
      }
      return None;
    }
    let target = resolve_relative_file(file, &binding.spec, &self.indexed_files)?;
    self
      .file(&target)?
      .fn_defs
      .get(&binding.name)
      .map(|def| (def, target))
  }
}

fn collect_imports(root: TsNode, source: &str, out: &mut FileFacts) {
  walk(root, &mut |node| match node.kind() {
    "import_statement" => {
      let Some(spec) = node
        .child_by_field_name("source")
        .and_then(|n| string_literal_text(n, source))
      else {
        return;
      };
      for i in 0..node.named_child_count() {
        let Some(clause) = node.named_child(i) else {
          continue;
        };
        if clause.kind() == "import_clause" {
          collect_import_clause(clause, source, &spec, out);
        }
      }
    }
    "variable_declarator" => {
      let Some(spec) = node
        .child_by_field_name("value")
        .and_then(|value| require_call_spec(value, source))
      else {
        return;
      };
      let Some(name) = node.child_by_field_name("name") else {
        return;
      };
      match name.kind() {
        "identifier" => {
          insert_import(
            out,
            node_text(name, source),
            ImportBinding {
              spec,
              name: DEFAULT_IMPORT.to_owned(),
              is_default: true,
            },
          );
        }
        "object_pattern" => {
          for i in 0..name.named_child_count() {
            let Some(child) = name.named_child(i) else {
              continue;
            };
            match child.kind() {
              "shorthand_property_identifier_pattern" => {
                let local = node_text(child, source);
                insert_import(
                  out,
                  local.clone(),
                  ImportBinding {
                    spec: spec.clone(),
                    name: local,
                    is_default: false,
                  },
                );
              }
              "pair_pattern" => {
                let (Some(key), Some(value)) = (
                  child.child_by_field_name("key"),
                  child.child_by_field_name("value"),
                ) else {
                  continue;
                };
                if value.kind() != "identifier" {
                  continue;
                }
                insert_import(
                  out,
                  node_text(value, source),
                  ImportBinding {
                    spec: spec.clone(),
                    name: node_text(key, source),
                    is_default: false,
                  },
                );
              }
              _ => {}
            }
          }
        }
        _ => {}
      }
    }
    _ => {}
  });
}

fn collect_import_clause(node: TsNode, source: &str, spec: &str, out: &mut FileFacts) {
  for i in 0..node.named_child_count() {
    let Some(child) = node.named_child(i) else {
      continue;
    };
    match child.kind() {
      "identifier" => {
        insert_import(
          out,
          node_text(child, source),
          ImportBinding {
            spec: spec.to_owned(),
            name: DEFAULT_IMPORT.to_owned(),
            is_default: true,
          },
        );
      }
      "namespace_import" => {
        let Some(local) = child
          .named_child(child.named_child_count().saturating_sub(1))
          .filter(|n| n.kind() == "identifier")
        else {
          continue;
        };
        insert_import(
          out,
          node_text(local, source),
          ImportBinding {
            spec: spec.to_owned(),
            name: "*".to_owned(),
            is_default: true,
          },
        );
      }
      "named_imports" => {
        for j in 0..child.named_child_count() {
          let Some(specifier) = child.named_child(j) else {
            continue;
          };
          if specifier.kind() != "import_specifier" {
            continue;
          }
          let Some(name) = specifier.child_by_field_name("name") else {
            continue;
          };
          let local = specifier.child_by_field_name("alias").unwrap_or(name);
          insert_import(
            out,
            node_text(local, source),
            ImportBinding {
              spec: spec.to_owned(),
              name: node_text(name, source),
              is_default: false,
            },
          );
        }
      }
      _ => {}
    }
  }
}

fn insert_import(out: &mut FileFacts, local: String, binding: ImportBinding) {
  if local.is_empty() {
    return;
  }
  out.imports.entry(local).or_insert(binding);
}

fn collect_tables(root: TsNode, source: &str, out: &mut FileFacts) {
  walk(root, &mut |node| match node.kind() {
    "enum_declaration" => {
      let (Some(name), Some(body)) = (
        node.child_by_field_name("name"),
        node.child_by_field_name("body"),
      ) else {
        return;
      };
      let mut table = HashMap::new();
      for i in 0..body.named_child_count() {
        let Some(member) = body.named_child(i) else {
          continue;
        };
        if member.kind() != "enum_assignment" {
          continue;
        }
        let (Some(key), Some(value)) = (
          member.child_by_field_name("name"),
          member.child_by_field_name("value"),
        ) else {
          continue;
        };
        if let Some(value) = string_literal_text(value, source) {
          table.insert(node_text(key, source), value);
        }
      }
      merge_table(out, node_text(name, source), table);
    }
    "variable_declarator" => {
      let (Some(name), Some(value)) = (
        node.child_by_field_name("name"),
        node.child_by_field_name("value"),
      ) else {
        return;
      };
      if name.kind() != "identifier" {
        return;
      }
      let name = node_text(name, source);
      let value = unwrap_expr(value);
      if value.kind() == "string" {
        if let Some(text) = string_literal_text(value, source) {
          out.consts.insert(name, text);
        }
        return;
      }
      if let Some(table) = string_table(value, source) {
        merge_table(out, name, table);
      }
    }
    _ => {}
  });
}

fn merge_table(out: &mut FileFacts, name: String, table: HashMap<String, String>) {
  if name.is_empty() || table.is_empty() {
    return;
  }
  out.tables.entry(name).or_default().extend(table);
}

/// A string-valued object literal or `Object.freeze({…})`.
fn string_table(value: TsNode, source: &str) -> Option<HashMap<String, String>> {
  let object = match value.kind() {
    "object" => value,
    "call_expression" => {
      let freeze = value
        .child_by_field_name("function")
        .map(|callee| node_text(callee, source).ends_with("Object.freeze"))
        .unwrap_or(false);
      if !freeze {
        return None;
      }
      value
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(0))
        .map(unwrap_expr)
        .filter(|first| first.kind() == "object")?
    }
    _ => return None,
  };
  let mut table = HashMap::new();
  for i in 0..object.named_child_count() {
    let Some(member) = object.named_child(i) else {
      continue;
    };
    if member.kind() != "pair" {
      continue;
    }
    let Some(key) = member.child_by_field_name("key") else {
      continue;
    };
    let key = match key.kind() {
      "identifier" | "property_identifier" => node_text(key, source),
      "string" => string_literal_text(key, source)?,
      _ => continue,
    };
    let Some(value) = member
      .child_by_field_name("value")
      .and_then(|v| string_literal_text(v, source))
    else {
      continue;
    };
    table.insert(key, value);
  }
  Some(table)
}

fn collect_fn_defs(root: TsNode, source: &str, out: &mut HashMap<String, FnDef>) {
  for i in 0..root.named_child_count() {
    let Some(child) = root.named_child(i) else {
      continue;
    };
    match child.kind() {
      "function_declaration" => {
        if let Some((name, def)) = function_def(child, source) {
          out.insert(name, def);
        }
      }
      "lexical_declaration" | "variable_declaration" => collect_const_fn_defs(child, source, out),
      "export_statement" => {
        let Some(declaration) = child.child_by_field_name("declaration") else {
          continue;
        };
        match declaration.kind() {
          "function_declaration" => {
            if let Some((name, def)) = function_def(declaration, source) {
              out.insert(name, def);
            }
          }
          "lexical_declaration" | "variable_declaration" => {
            collect_const_fn_defs(declaration, source, out);
          }
          _ => {}
        }
      }
      _ => {}
    }
  }
}

fn collect_const_fn_defs(declaration: TsNode, source: &str, out: &mut HashMap<String, FnDef>) {
  for i in 0..declaration.named_child_count() {
    let Some(declarator) = declaration.named_child(i) else {
      continue;
    };
    if declarator.kind() != "variable_declarator" {
      continue;
    }
    let (Some(name), Some(value)) = (
      declarator.child_by_field_name("name"),
      declarator.child_by_field_name("value"),
    ) else {
      continue;
    };
    let value = unwrap_expr(value);
    if name.kind() != "identifier"
      || !matches!(
        value.kind(),
        "arrow_function" | "function" | "function_expression"
      )
    {
      continue;
    }
    if let Some(def) = fn_def(value, source) {
      out.insert(node_text(name, source), def);
    }
  }
}

fn function_def(node: TsNode, source: &str) -> Option<(String, FnDef)> {
  let name = node.child_by_field_name("name")?;
  Some((node_text(name, source), fn_def(node, source)?))
}

fn fn_def(node: TsNode, source: &str) -> Option<FnDef> {
  let params = node.child_by_field_name("parameters")?;
  let param = params.named_child(0).and_then(|first| match first.kind() {
    "identifier" => Some(node_text(first, source)),
    "required_parameter" | "optional_parameter" => first
      .child_by_field_name("pattern")
      .filter(|pattern| pattern.kind() == "identifier")
      .map(|pattern| node_text(pattern, source)),
    _ => None,
  });
  let body = node.child_by_field_name("body")?;
  let direct = param
    .as_deref()
    .map(|param| is_named_object_type(body, source, param))
    .unwrap_or(false);
  let delegate = param
    .as_deref()
    .and_then(|param| delegate_call(body, source, param));
  Some(FnDef {
    param,
    direct,
    delegate,
  })
}

/// S4 a–c: the body builds `new *ObjectType({ name: <param> })`.
fn is_named_object_type(node: TsNode, source: &str, param: &str) -> bool {
  if node.kind() == "new_expression" {
    if let Some((constructor, options)) = object_type_constructor(node, source) {
      if !constructor.contains("Input") {
        if let Some(name) = object_member(options, source, "name") {
          if mentions(name.0, source, param) {
            return true;
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    let Some(child) = node.named_child(i) else {
      continue;
    };
    if is_named_object_type(child, source, param) {
      return true;
    }
  }
  false
}

/// S4′: a same-file callee that receives `param` as its first argument.
fn delegate_call(node: TsNode, source: &str, param: &str) -> Option<String> {
  if node.kind() == "call_expression" {
    let function = node.child_by_field_name("function")?;
    if function.kind() == "identifier" {
      let first = node
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(0));
      if let Some(first) = first {
        if first.kind() == "identifier" && node_text(first, source) == param {
          return Some(node_text(function, source));
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    let Some(child) = node.named_child(i) else {
      continue;
    };
    if let Some(found) = delegate_call(child, source, param) {
      return Some(found);
    }
  }
  None
}

fn mentions(node: TsNode, source: &str, ident: &str) -> bool {
  if node.kind() == "identifier" && node_text(node, source) == ident {
    return true;
  }
  for i in 0..node.named_child_count() {
    let Some(child) = node.named_child(i) else {
      continue;
    };
    if mentions(child, source, ident) {
      return true;
    }
  }
  false
}

fn collect_type_decls(
  root: TsNode,
  source: &str,
  facts: &ParsedFacts,
  file: &str,
) -> (HashMap<String, TypeDecl>, HashMap<String, TypeShape>) {
  let mut out = HashMap::new();
  let mut shapes = HashMap::new();
  walk(root, &mut |node| {
    if node.kind() != "variable_declarator" {
      return;
    }
    let (Some(name), Some(value)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("value"),
    ) else {
      return;
    };
    if name.kind() != "identifier" {
      return;
    }
    let value = unwrap_expr(value);
    let decl = match value.kind() {
      "new_expression" => object_type_name(value, source).map(TypeDecl::ObjectType),
      "call_expression" => factory_type_name(facts, file, value, source).map(TypeDecl::Factory),
      "identifier" => Some(TypeDecl::Alias(node_text(value, source))),
      _ => None,
    };
    if let Some(decl) = decl {
      let key = node_text(name, source);
      if let Some(shape) = type_shape_from_value(value, source, facts, file) {
        shapes.entry(key.clone()).or_insert(shape);
      }
      out.entry(key).or_insert(decl);
    }
  });
  (out, shapes)
}

/// The P-38 descriptor of an object-type value: the service identifier of a
/// `new *ObjectType({...})`, or the guarded factory's model argument.
fn type_shape_from_value(
  value: TsNode,
  source: &str,
  facts: &ParsedFacts,
  file: &str,
) -> Option<TypeShape> {
  let line = line_number(value.start_position().row);
  match value.kind() {
    "new_expression" => {
      let (_, options) = object_type_constructor(value, source)?;
      Some(TypeShape::Object {
        service: object_ident(options, source, "service"),
        line,
      })
    }
    "call_expression" => {
      let type_name = factory_type_name(facts, file, value, source)?;
      let callee = value
        .child_by_field_name("function")
        .map(|callee| node_text(callee, source))?;
      let model_arg = value
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(1))
        .filter(|arg| arg.kind() == "identifier")
        .map(|arg| node_text(arg, source));
      Some(TypeShape::Factory {
        callee,
        model_arg,
        type_name,
        line,
      })
    }
    _ => None,
  }
}

/// `mongoose.model('X')` / `createModelWithPlugins('X', …)` — the literal model
/// name of a call. Kept in sync with `ctxspan-extract-mongo`
/// (`model_call_collection` / `model_call_name`).
fn model_literal_from_call(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "call_expression" {
    return None;
  }
  let function = node.child_by_field_name("function")?;
  let callee = node_text(function, source);
  let is_model_call = callee == "createModelWithPlugins"
    || callee == "createModel"
    || callee.ends_with(".model")
    || callee == "mongoose.model";
  if !is_model_call {
    return None;
  }
  node
    .child_by_field_name("arguments")
    .and_then(|args| args.named_child(0))
    .and_then(|first| string_literal_text(first, source))
}

fn collect_model_bindings(root: TsNode, source: &str, out: &mut FileFacts) {
  walk(root, &mut |node| {
    if node.kind() != "variable_declarator" {
      return;
    }
    let (Some(name), Some(value)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("value"),
    ) else {
      return;
    };
    if name.kind() != "identifier" {
      return;
    }
    let Some(literal) = model_literal_from_call(unwrap_expr(value), source) else {
      return;
    };
    out
      .model_bindings
      .entry(node_text(name, source))
      .or_insert_with(|| literal.clone());
  });
}

/// Service classes with a provable model: `super('<Lit>')`,
/// `super(<Model>.modelName)` or `this._model = mongoose.model('<Lit>')`.
fn collect_class_models(
  root: TsNode,
  source: &str,
  facts: &ParsedFacts,
  file: &str,
) -> HashMap<String, ClassModel> {
  let mut out = HashMap::new();
  walk(root, &mut |node| {
    if node.kind() != "class_declaration" {
      return;
    }
    let (Some(name), Some(body)) = (
      node.child_by_field_name("name"),
      node.child_by_field_name("body"),
    ) else {
      return;
    };
    if let Some(model) = class_model(body, source, facts, file) {
      out.entry(node_text(name, source)).or_insert(model);
    }
  });
  out
}

fn class_model(body: TsNode, source: &str, facts: &ParsedFacts, file: &str) -> Option<ClassModel> {
  for i in 0..body.named_child_count() {
    let Some(member) = body.named_child(i) else {
      continue;
    };
    if member.kind() != "method_definition" {
      continue;
    }
    let is_constructor = member
      .child_by_field_name("name")
      .map(|name| node_text(name, source) == "constructor")
      .unwrap_or(false);
    if !is_constructor {
      continue;
    }
    let Some(inner) = member.child_by_field_name("body") else {
      continue;
    };
    if let Some(model) = constructor_model(inner, source, facts, file) {
      return Some(model);
    }
    if let Some(model) = body_model(inner, source) {
      return Some(model);
    }
  }
  body_model(body, source)
}

fn constructor_model(
  body: TsNode,
  source: &str,
  facts: &ParsedFacts,
  file: &str,
) -> Option<ClassModel> {
  let mut found: Option<ClassModel> = None;
  walk(body, &mut |node| {
    if found.is_some() || node.kind() != "call_expression" {
      return;
    }
    let Some(function) = node.child_by_field_name("function") else {
      return;
    };
    if node_text(function, source) != "super" {
      return;
    }
    let Some(first) = node
      .child_by_field_name("arguments")
      .and_then(|args| args.named_child(0))
    else {
      return;
    };
    let line = line_number(first.start_position().row);
    let model = if let Some(literal) = string_literal_text(first, source) {
      Some(ClassModel {
        model: literal,
        form: ModelForm::SuperLiteral,
        line,
      })
    } else {
      model_name_member(first, source).and_then(|symbol| {
        resolve_model_literal(facts, file, &symbol, 0).map(|model| ClassModel {
          model,
          form: ModelForm::ModelModelName,
          line,
        })
      })
    };
    if model.is_some() {
      found = model;
    }
  });
  found
}

/// `<Model>.modelName` → the model identifier.
fn model_name_member(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "member_expression" {
    return None;
  }
  let property = node.child_by_field_name("property")?;
  if node_text(property, source) != "modelName" {
    return None;
  }
  let object = node.child_by_field_name("object")?;
  (object.kind() == "identifier").then(|| node_text(object, source))
}

fn body_model(body: TsNode, source: &str) -> Option<ClassModel> {
  let mut found: Option<ClassModel> = None;
  walk(body, &mut |node| {
    if found.is_some() || node.kind() != "assignment_expression" {
      return;
    }
    let (Some(left), Some(right)) = (
      node.child_by_field_name("left"),
      node.child_by_field_name("right"),
    ) else {
      return;
    };
    if !is_model_field(left, source) {
      return;
    }
    if let Some(model) = model_literal_from_call(unwrap_expr(right), source) {
      found = Some(ClassModel {
        model,
        form: ModelForm::ThisModelLiteral,
        line: line_number(right.start_position().row),
      });
    }
  });
  found
}

fn is_model_field(node: TsNode, source: &str) -> bool {
  if node.kind() != "member_expression" {
    return false;
  }
  let (Some(object), Some(property)) = (
    node.child_by_field_name("object"),
    node.child_by_field_name("property"),
  ) else {
    return false;
  };
  object.kind() == "this" && matches!(node_text(property, source).as_str(), "_model" | "model")
}

/// The literal model name behind a symbol: a local `mongoose.model('<X>')`
/// binding, an import chain, or the module's default export.
fn resolve_model_literal(
  facts: &ParsedFacts,
  file: &str,
  symbol: &str,
  depth: usize,
) -> Option<String> {
  if depth > 3 || symbol.is_empty() {
    return None;
  }
  let found = facts.file(file)?;
  if let Some(literal) = found.model_bindings.get(symbol) {
    return Some(literal.clone());
  }
  if let Some(binding) = found.imports.get(symbol) {
    let target = facts.resolve_spec(file, &binding.spec)?;
    let name = if binding.is_default {
      symbol
    } else {
      binding.name.as_str()
    };
    if let Some(literal) = resolve_model_literal(facts, &target, name, depth + 1) {
      return Some(literal);
    }
    return model_literal_from_module(facts, &target, depth + 1);
  }
  if let Some(spec) = found.barrel.as_deref() {
    let target = facts.resolve_spec(file, spec)?;
    return resolve_model_literal(facts, &target, symbol, depth + 1)
      .or_else(|| model_literal_from_module(facts, &target, depth + 1));
  }
  None
}

fn model_literal_from_module(facts: &ParsedFacts, file: &str, depth: usize) -> Option<String> {
  if depth > 3 {
    return None;
  }
  let found = facts.file(file)?;
  if let Some(literal) = &found.model_literal {
    return Some(literal.clone());
  }
  match &found.export {
    ExportKind::Alias(symbol) => resolve_model_literal(facts, file, symbol, depth + 1)
      .or_else(|| model_literal_from_module(facts, file, depth + 1)),
    ExportKind::Barrel(spec) => {
      let target = facts.resolve_spec(file, spec)?;
      model_literal_from_module(facts, &target, depth + 1)
    }
    _ => None,
  }
}

fn collect_exports(
  root: TsNode,
  source: &str,
  facts: &ParsedFacts,
  file: &str,
  out: &mut FileFacts,
) {
  for i in 0..root.named_child_count() {
    let Some(child) = root.named_child(i) else {
      continue;
    };
    match child.kind() {
      "expression_statement" => {
        let Some(expr) = child.named_child(0) else {
          continue;
        };
        if expr.kind() != "assignment_expression" {
          continue;
        }
        let (Some(left), Some(right)) = (
          expr.child_by_field_name("left"),
          expr.child_by_field_name("right"),
        ) else {
          continue;
        };
        if !is_module_exports(left, source) {
          continue;
        }
        out.export = export_kind(right, source, facts, file);
        if let ExportKind::Barrel(spec) = &out.export {
          out.barrel = Some(spec.clone());
        }
        record_export_value(out, right, source, facts, file);
      }
      "export_statement" => {
        if let Some(value) = child.child_by_field_name("value") {
          out.export = export_kind(value, source, facts, file);
          record_export_value(out, value, source, facts, file);
          continue;
        }
        let Some(spec) = child
          .child_by_field_name("source")
          .and_then(|n| string_literal_text(n, source))
        else {
          continue;
        };
        let mut clause = None;
        for j in 0..child.named_child_count() {
          let Some(part) = child.named_child(j) else {
            continue;
          };
          if part.kind() == "export_clause" {
            clause = Some(part);
          }
        }
        let Some(clause) = clause else {
          out.reexports.push(Reexport {
            imported: "*".to_owned(),
            local: "*".to_owned(),
            spec,
          });
          continue;
        };
        for j in 0..clause.named_child_count() {
          let Some(specifier) = clause.named_child(j) else {
            continue;
          };
          if specifier.kind() != "export_specifier" {
            continue;
          }
          let Some(name) = specifier.child_by_field_name("name") else {
            continue;
          };
          let imported = node_text(name, source);
          if imported.is_empty() {
            continue;
          }
          let local = specifier
            .child_by_field_name("alias")
            .map(|alias| node_text(alias, source))
            .unwrap_or_else(|| imported.clone());
          out.reexports.push(Reexport {
            imported,
            local,
            spec: spec.clone(),
          });
        }
      }
      _ => {}
    }
  }
}

/// The P-38 facts of a default export: object-type service / factory model.
fn record_export_value(
  out: &mut FileFacts,
  value: TsNode,
  source: &str,
  facts: &ParsedFacts,
  file: &str,
) {
  let value = unwrap_expr(value);
  if let Some(literal) = model_literal_from_call(value, source) {
    out.model_literal = Some(literal);
  }
  if out.default_shape.is_none() {
    out.default_shape = type_shape_from_value(value, source, facts, file);
  }
}

fn export_kind(value: TsNode, source: &str, facts: &ParsedFacts, file: &str) -> ExportKind {
  match value.kind() {
    "object" => ExportKind::Object,
    "identifier" => ExportKind::Alias(node_text(value, source)),
    "call_expression" => {
      if let Some(spec) = require_call_spec(value, source) {
        return ExportKind::Barrel(spec);
      }
      if let Some(name) = callee_name(value, source) {
        if SCHEMA_MIXINS.contains(&name.as_str()) {
          return ExportKind::Mixin;
        }
      }
      factory_type_name(facts, file, value, source)
        .map(ExportKind::TypeName)
        .unwrap_or(ExportKind::Other)
    }
    "member_expression" | "parenthesized_expression" => require_call_spec(value, source)
      .map(ExportKind::Barrel)
      .unwrap_or(ExportKind::Other),
    _ => ExportKind::Other,
  }
}

fn factory_type_name(
  facts: &ParsedFacts,
  file: &str,
  call: TsNode,
  source: &str,
) -> Option<String> {
  // S1: plain identifier callee.
  let callee = call.child_by_field_name("function")?;
  if callee.kind() != "identifier" {
    return None;
  }
  let callee = node_text(callee, source);
  // S5: the name is the first argument, a string literal.
  let literal = call
    .child_by_field_name("arguments")
    .and_then(|args| args.named_child(0))
    .and_then(|first| string_literal_text(first, source))?;
  facts.factory_type_name(file, &callee, &literal)
}

fn object_type_constructor<'a>(node: TsNode<'a>, source: &str) -> Option<(String, TsNode<'a>)> {
  let constructor = node.child_by_field_name("constructor")?;
  let name = match constructor.kind() {
    "identifier" => node_text(constructor, source),
    "member_expression" => node_text(constructor.child_by_field_name("property")?, source),
    _ => return None,
  };
  if !name.ends_with("ObjectType") {
    return None;
  }
  let options = node
    .child_by_field_name("arguments")
    .and_then(|args| args.named_child(0))
    .filter(|first| first.kind() == "object")?;
  Some((name, options))
}

pub(crate) fn object_type_name(node: TsNode, source: &str) -> Option<String> {
  let (constructor, options) = object_type_constructor(node, source)?;
  if constructor.contains("Input") {
    return None;
  }
  object_member(options, source, "name").and_then(|(name, _)| string_literal_text(name, source))
}

pub(crate) fn is_module_exports(node: TsNode, source: &str) -> bool {
  if node.kind() != "member_expression" {
    return false;
  }
  let (Some(object), Some(property)) = (
    node.child_by_field_name("object"),
    node.child_by_field_name("property"),
  ) else {
    return false;
  };
  object.kind() == "identifier"
    && node_text(object, source) == "module"
    && node_text(property, source) == "exports"
}

pub(crate) fn callee_name(node: TsNode, source: &str) -> Option<String> {
  let function = node.child_by_field_name("function")?;
  let name = match function.kind() {
    "identifier" => node_text(function, source),
    "member_expression" => function
      .child_by_field_name("property")
      .map(|property| node_text(property, source))
      .unwrap_or_default(),
    _ => return None,
  };
  (!name.is_empty()).then_some(name)
}

/// `require('./x')`, `(require('./x'))`, `require('./x').default`.
pub(crate) fn require_call_spec(node: TsNode, source: &str) -> Option<String> {
  match node.kind() {
    "call_expression" => {
      let function = node.child_by_field_name("function")?;
      if function.kind() != "identifier" || node_text(function, source) != "require" {
        return None;
      }
      node
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(0))
        .and_then(|arg| string_literal_text(arg, source))
    }
    "member_expression" => {
      let object = node.child_by_field_name("object")?;
      require_call_spec(object, source)
    }
    "parenthesized_expression" | "as_expression" => node
      .named_child(0)
      .and_then(|inner| require_call_spec(inner, source)),
    _ => None,
  }
}

pub(crate) fn unwrap_expr(node: TsNode) -> TsNode {
  match node.kind() {
    "as_expression" | "satisfies_expression" => node
      .child_by_field_name("expression")
      .or_else(|| node.named_child(0))
      .map(unwrap_expr)
      .unwrap_or(node),
    "parenthesized_expression" => node.named_child(0).map(unwrap_expr).unwrap_or(node),
    _ => node,
  }
}

/// A member of an object literal: `key: value`, `key() {}` or `key,`.
/// Returns the value node and its line (the method node itself for methods).
pub(crate) fn object_member<'a>(
  object: TsNode<'a>,
  source: &str,
  key: &str,
) -> Option<(TsNode<'a>, u32)> {
  for i in 0..object.named_child_count() {
    let child = object.named_child(i)?;
    let found = match child.kind() {
      "pair" => pair_key(child, source)
        .filter(|name| name == key)
        .and_then(|_| child.child_by_field_name("value")),
      "method_definition" => child
        .child_by_field_name("name")
        .filter(|name| node_text(*name, source) == key)
        .map(|_| child),
      "shorthand_property_identifier" => (node_text(child, source) == key).then_some(child),
      _ => None,
    };
    if let Some(found) = found {
      return Some((found, line_number(child.start_position().row)));
    }
  }
  None
}

pub(crate) fn object_value<'a>(object: TsNode<'a>, source: &str, key: &str) -> Option<TsNode<'a>> {
  object_member(object, source, key).map(|(value, _)| value)
}

pub(crate) fn object_literal(object: TsNode, source: &str, key: &str) -> Option<String> {
  object_value(object, source, key).and_then(|value| string_literal_text(value, source))
}

pub(crate) fn object_ident(object: TsNode, source: &str, key: &str) -> Option<String> {
  let value = object_value(object, source, key)?;
  (value.kind() == "identifier").then(|| node_text(value, source))
}

pub(crate) fn pair_key(pair: TsNode, source: &str) -> Option<String> {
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

/// Mirrors the JS helper `word.replace(/\b\w/g, l => l.toLowerCase())`: every
/// character that starts a `[A-Za-z0-9_]` run is lowercased, not every
/// uppercase letter. `MetadataAggregatorColumn → metadataAggregatorColumn`.
pub(crate) fn decapitalize(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  let mut in_word = false;
  for c in s.chars() {
    let word = c.is_ascii_alphanumeric() || c == '_';
    if word && !in_word {
      out.extend(c.to_lowercase());
    } else {
      out.push(c);
    }
    in_word = word;
  }
  out
}

pub(crate) fn string_literal_text(node: TsNode, source: &str) -> Option<String> {
  if node.kind() != "string" {
    return None;
  }
  Some(unquote(&node_text(node, source)))
}

pub(crate) fn unquote(s: &str) -> String {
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

/// Test/spec schemas must never pollute the graph; every pass applies this.
pub(crate) fn is_test_path(file_path: &str) -> bool {
  let lower = file_path.to_ascii_lowercase();
  lower.starts_with("tests/")
    || lower.contains("/tests/")
    || lower.contains("/__tests__/")
    || lower.contains("/__mocks__/")
    || lower.ends_with(".spec.js")
    || lower.ends_with(".spec.ts")
    || lower.ends_with(".spec.jsx")
    || lower.ends_with(".spec.tsx")
    || lower.ends_with(".test.js")
    || lower.ends_with(".test.ts")
    || lower.ends_with(".test.jsx")
    || lower.ends_with(".test.tsx")
}

pub(crate) fn node_text(node: TsNode, source: &str) -> String {
  node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

fn walk(node: TsNode, f: &mut impl FnMut(TsNode)) {
  f(node);
  for i in 0..node.named_child_count() {
    if let Some(child) = node.named_child(i) {
      walk(child, f);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn facts(files: &[(&str, &str)]) -> ParsedFacts {
    let mut parsed = Vec::new();
    for (path, source) in files {
      let tree = crate::parse::parse_source(source, path).expect("parse");
      parsed.push(((*path).to_owned(), (*source).to_owned(), tree));
    }
    let indexed: HashSet<String> = files.iter().map(|(path, _)| (*path).to_owned()).collect();
    ParsedFacts::build(&parsed, &indexed)
  }

  fn type_decl(facts: &ParsedFacts, file: &str, symbol: &str) -> Option<TypeDecl> {
    facts.file(file)?.type_decls.get(symbol).cloned()
  }

  #[test]
  fn decapitalize_js_semantics() {
    assert_eq!(decapitalize("Order"), "order");
    assert_eq!(decapitalize("vcs"), "vcs");
    assert_eq!(decapitalize("dataProviders"), "dataProviders");
    assert_eq!(decapitalize("Me"), "me");
    assert_eq!(decapitalize("tikTok"), "tikTok");
    assert_eq!(
      decapitalize("MetadataAggregatorColumn"),
      "metadataAggregatorColumn"
    );
    assert_eq!(decapitalize("Foo Bar"), "foo bar");
  }

  #[test]
  fn enum_table_from_ts_enum() {
    let facts = facts(&[(
      "src/subscriptions/enums.ts",
      "export enum SUBSCRIPTIONS {\n  JOB = 'job',\n  PROJECT = 'project',\n}\n",
    )]);
    let tables = &facts.file("src/subscriptions/enums.ts").unwrap().tables;
    let table = tables.get("SUBSCRIPTIONS").expect("table");
    assert_eq!(table.get("JOB").map(String::as_str), Some("job"));
    assert_eq!(table.get("PROJECT").map(String::as_str), Some("project"));
  }

  #[test]
  fn const_table_from_object_freeze() {
    let facts = facts(&[(
      "src/enums.ts",
      "export const SUBSCRIPTIONS = Object.freeze({ JOB: 'job' }) as const;\n",
    )]);
    let tables = &facts.file("src/enums.ts").unwrap().tables;
    let table = tables.get("SUBSCRIPTIONS").expect("table");
    assert_eq!(table.get("JOB").map(String::as_str), Some("job"));
  }

  #[test]
  fn type_name_from_new_object_type() {
    let facts = facts(&[(
      "src/types/AccountType.ts",
      "export const AccountType: T = new CustomGraphQLObjectType({ name: 'Account', fields: {} });\n",
    )]);
    assert_eq!(
      type_decl(&facts, "src/types/AccountType.ts", "AccountType"),
      Some(TypeDecl::ObjectType("Account".to_owned()))
    );
  }

  #[test]
  fn reexport_star_followed() {
    let facts = facts(&[
      (
        "src/types/AccountType/index.ts",
        "export * from './query';\n",
      ),
      (
        "src/types/AccountType/query.ts",
        "export const AccountType = new CustomGraphQLObjectType({ name: 'Account' });\n",
      ),
    ]);
    assert_eq!(
      facts.resolve_type_name("src/types/AccountType/index.ts", "AccountType"),
      Some("Account".to_owned())
    );
  }

  #[test]
  fn barrel_cycle_terminates() {
    let facts = facts(&[
      ("src/a/index.ts", "module.exports = require('./x');\n"),
      ("src/a/x.ts", "export * from './index';\n"),
    ]);
    // The cycle is cut by the visited set: no type name, no hang.
    assert_eq!(facts.resolve_type_name("src/a/x.ts", "Missing"), None);
  }

  #[test]
  fn factory_guard_local_object_type_name() {
    let facts = facts(&[(
      "src/types/X.js",
      "function makeType(name, model) {\n  return new CustomGraphQLObjectType({name: capitalize(name), fields: {}});\n}\nconst X = makeType('X', Model);\n",
    )]);
    assert_eq!(
      type_decl(&facts, "src/types/X.js", "X"),
      Some(TypeDecl::Factory("X".to_owned()))
    );
  }

  #[test]
  fn factory_guard_default_export_form() {
    let facts = facts(&[
      (
        "src/helpers/factory.js",
        "function mongooseSchemaToGraphQLType(name, model, options) {\n  return new CustomGraphQLObjectType({name: capitalize(name), fields: {}});\n}\nmodule.exports = mongooseSchemaToGraphQLType;\nmodule.exports.mongooseSchemaToGraphQLType = mongooseSchemaToGraphQLType;\n",
      ),
      (
        "src/types/ActivityLog.js",
        "const mongooseSchemaToGraphQLType = require('../helpers/factory');\nmodule.exports = mongooseSchemaToGraphQLType('ActivityLog', Model, {});\n",
      ),
    ]);
    assert_eq!(
      facts.file("src/types/ActivityLog.js").unwrap().export,
      ExportKind::TypeName("ActivityLog".to_owned())
    );
  }

  #[test]
  fn factory_guard_one_hop_delegation() {
    let helper = "function inner(name, model) {\n  return new CustomGraphQLObjectType({name: capitalize(name), fields: {}});\n}\nfunction outer(name, model, options) {\n  return inner(name, model);\n}\nmodule.exports = outer;\nmodule.exports.outer = outer;\nmodule.exports.inner = inner;\n";
    let proven = facts(&[
      ("src/helpers/factory.js", helper),
      (
        "src/types/Order.js",
        "import outer from '../helpers/factory';\nexport const OrderType = outer('Order', Model, {});\n",
      ),
    ]);
    assert_eq!(
      type_decl(&proven, "src/types/Order.js", "OrderType"),
      Some(TypeDecl::Factory("Order".to_owned()))
    );

    // A delegation that passes a different first argument proves nothing.
    let broken = facts(&[
      (
        "src/helpers/factory.js",
        "function inner(name, model) {\n  return new CustomGraphQLObjectType({name: capitalize(name), fields: {}});\n}\nfunction outer(name, model) {\n  return inner(model, name);\n}\nmodule.exports = outer;\nmodule.exports.outer = outer;\n",
      ),
      (
        "src/types/Broken.js",
        "import outer from '../helpers/factory';\nexport const BrokenType = outer('Broken', Model, {});\n",
      ),
    ]);
    assert_eq!(
      type_decl(&broken, "src/types/Broken.js", "BrokenType"),
      None
    );
  }

  #[test]
  fn factory_guard_rejects_input_object_type() {
    let facts = facts(&[(
      "src/types/Input.js",
      "function makeInput(name) {\n  return new GraphQLInputObjectType({name: capitalize(name), fields: {}});\n}\nconst X = makeInput('XInput');\n",
    )]);
    assert_eq!(type_decl(&facts, "src/types/Input.js", "X"), None);
  }

  #[test]
  fn factory_guard_rejects_fixed_or_absent_name() {
    let fixed = facts(&[(
      "src/types/Fixed.js",
      "function makeType(name) {\n  return new GraphQLObjectType({name: 'Fixed', fields: {}});\n}\nconst X = makeType('X');\n",
    )]);
    assert_eq!(type_decl(&fixed, "src/types/Fixed.js", "X"), None);

    let absent = facts(&[(
      "src/types/Absent.js",
      "function makeType(name) {\n  return {name};\n}\nconst X = makeType('X');\n",
    )]);
    assert_eq!(type_decl(&absent, "src/types/Absent.js", "X"), None);
  }
}
