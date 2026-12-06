use std::collections::{HashMap, HashSet};

use ctxspan_core::{line_number, Edge, Node};
use tree_sitter::Node as TsNode;

use crate::module_facts::{
  callee_name, decapitalize, is_module_exports, is_test_path, node_text, object_ident,
  object_literal, object_member, object_type_name, object_value, require_call_spec,
  resolve_relative_file, string_literal_text, unwrap_expr, ExportKind, ParsedFacts, SCHEMA_MIXINS,
};
use crate::p38;
use crate::schema::SCHEMA_CONFIDENCE;
use crate::{push_resolves_edge, push_resolves_with, HandlerResolver};

const OP_TYPES: &[&str] = &["Query", "Mutation", "Subscription"];

/// `RESOLVES` confidence for a declared resolver.
const RESOLVER_CONFIDENCE: f32 = 0.90;
/// A `withFilter(…)` filter is the guard, not the iterator itself.
const SUBSCRIPTION_FILTER_CONFIDENCE: f32 = 0.70;
/// A schema container (`root` / `namespace` / `scope`) contains a field.
const CONTAINS_CONFIDENCE: f32 = 0.90;
/// A generated CRUD leaf whose service class declares the method.
const SERVICE_RESOLVE_CONFIDENCE: f32 = 0.85;
/// Barrels/re-exports are followed at most this deep.
const MAX_BARREL_DEPTH: usize = 4;

#[derive(Debug, Clone)]
pub(crate) struct FieldDef {
  name: String,
  file_path: String,
  line: u32,
  /// `commonResolve` first, then the explicit `extensions` resolvers.
  resolvers: Vec<ResolverTarget>,
  /// Set by the v0.9.4 alias form (`activityLog: queries.activityLog`): the
  /// mixin that built the field, so its nested fields can be emitted under it.
  mixin: Option<MixinFields>,
}

/// `pickedQueries` / `pickedMutations` as written in the source.
#[derive(Debug, Clone, Default)]
pub(crate) enum PicksState {
  /// Option absent: the mixin's default set.
  #[default]
  Default,
  /// A literal array of string literals, with the per-element lines.
  Explicit(Vec<(String, u32)>),
  /// Identifier / call / spread: the set is unknown; only `extensions` count.
  Unknown,
}

/// `...require('./x')` inside `extensions`: expanded from the target module's
/// shape where the `ModuleIndex` exists. A local `...object` spread is expanded
/// eagerly at collection time.
#[derive(Debug, Clone)]
pub(crate) struct ExtensionSpread {
  pub spec: String,
  pub line: u32,
}

/// The mixin's `type:` expression, as P-38 needs it.
#[derive(Debug, Clone)]
pub(crate) enum TypeRef {
  /// `type: JobServiceType` — a symbol resolved through imports/barrels.
  Ident(String),
  /// `type: factory('<ProvenName>', <ModelArg>, …)`.
  Factory {
    callee: String,
    model_arg: Option<String>,
    type_name: Option<String>,
  },
}

/// What a `queryMixin` / `mutationsMixin` call contributes besides its root.
#[derive(Debug, Clone, Default)]
pub(crate) struct MixinFields {
  picks: PicksState,
  /// `extensions` members in source order.
  extensions: Vec<FieldDef>,
  /// `...require('./x')` spreads inside `extensions`.
  spreads: Vec<ExtensionSpread>,
  /// `mutationsMixin({ namespace: '<lit>' })` — one inner container.
  namespace: Option<(String, u32)>,
  /// `queryMixin({ scope: '<lit>' })` — the de-capitalized type name level.
  scope: Option<(String, u32)>,
  /// The mixin call line: evidence for generated (helper-convention) names.
  line: u32,
  type_ref: Option<TypeRef>,
}

#[derive(Debug, Clone)]
enum ResolverTarget {
  /// A resolver we create from an object method or inline function.
  NewFn {
    id: String,
    name: String,
    line: u32,
    confidence: f32,
  },
  /// A named function that the TypeScript extractor already indexed.
  Identifier {
    name: String,
    line: u32,
    confidence: f32,
    /// The file the identifier is declared in (cross-file descriptors point at
    /// their own module, not at the module that spreads them).
    file: String,
  },
}

impl ResolverTarget {
  fn confidence(&self) -> f32 {
    match self {
      ResolverTarget::NewFn { confidence, .. } | ResolverTarget::Identifier { confidence, .. } => {
        *confidence
      }
    }
  }

  fn dedupe_key(&self) -> String {
    match self {
      ResolverTarget::NewFn { id, .. } => format!("new:{id}"),
      ResolverTarget::Identifier { name, .. } => format!("ref:{name}"),
    }
  }
}

/// A resolver as declared in the source, before the field name is known.
///
/// `instantiate` applies the field to the naming rules, so the flat field path
/// and the cross-file (subscription descriptor) path share one implementation.
#[derive(Debug, Clone)]
pub(crate) enum ResolverShape {
  /// `identifier`, resolved callee, factory dispatch or a mixin's `commonResolve`.
  Named {
    name: String,
    line: u32,
    confidence: f32,
  },
  /// `resolve() {}` / `resolve: () => {}` → `fn:<file>#<field>.<key>`.
  Keyed {
    key: String,
    line: u32,
    confidence: f32,
  },
  /// `field: () => {}` → `fn:<file>#<field>`.
  Field { line: u32, confidence: f32 },
  /// A locally declared function used as the resolver → `fn:<file>#<name>`
  /// (the mixin `commonResolve` of the v0.9.4 alias form).
  LocalFn {
    name: String,
    line: u32,
    confidence: f32,
  },
}

impl ResolverShape {
  fn instantiate(&self, field: &str, file_path: &str) -> ResolverTarget {
    match self {
      ResolverShape::Named {
        name,
        line,
        confidence,
      } => ResolverTarget::Identifier {
        name: name.clone(),
        line: *line,
        confidence: *confidence,
        file: file_path.to_owned(),
      },
      ResolverShape::Keyed {
        key,
        line,
        confidence,
      } => ResolverTarget::NewFn {
        id: format!("fn:{file_path}#{field}.{key}"),
        name: format!("{field}.{key}"),
        line: *line,
        confidence: *confidence,
      },
      ResolverShape::Field { line, confidence } => ResolverTarget::NewFn {
        id: format!("fn:{file_path}#{field}"),
        name: field.to_owned(),
        line: *line,
        confidence: *confidence,
      },
      ResolverShape::LocalFn {
        name,
        line,
        confidence,
      } => ResolverTarget::NewFn {
        id: format!("fn:{file_path}#{name}"),
        name: name.clone(),
        line: *line,
        confidence: *confidence,
      },
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MixinKind {
  Query,
  Mutation,
}

impl MixinKind {
  fn from_callee(name: &str) -> Option<Self> {
    match name {
      "queryMixin" => Some(MixinKind::Query),
      "mutationsMixin" => Some(MixinKind::Mutation),
      _ => None,
    }
  }

  fn op_type(self) -> &'static str {
    match self {
      MixinKind::Query => "Query",
      MixinKind::Mutation => "Mutation",
    }
  }
}

/// A root operation produced by `queryMixin` / `mutationsMixin`.
#[derive(Debug, Clone)]
pub(crate) struct NamespaceDef {
  name: String,
  file_path: String,
  line: u32,
  kind: MixinKind,
  /// `commonResolve` first, then the explicit `extensions` resolvers.
  resolvers: Vec<ResolverTarget>,
  /// The mixin's own nested fields (generated picks, extensions, containers).
  mixin: MixinFields,
}

/// What a module exports for the schema assembler: flat field definitions (the
/// v0.9.4 contract) and namespaced roots.
#[derive(Debug, Clone, Default)]
pub(crate) struct ModuleShape {
  pub fields: Vec<FieldDef>,
  pub namespaces: Vec<NamespaceDef>,
}

pub(crate) struct GraphqlJsOutput {
  pub nodes: Vec<Node>,
  pub edges: Vec<Edge>,
}

/// Per-file context shared by every graphql-js pass.
pub(crate) struct FileCtx<'a> {
  pub source: &'a str,
  pub file_path: &'a str,
  pub locals: &'a HashMap<String, TsNode<'a>>,
  pub facts: &'a ParsedFacts,
  /// Resolver shapes of each file's default-export object. `None` while the
  /// shapes themselves are being collected (no cross-file lookups then).
  pub members: Option<&'a HashMap<String, Vec<(String, ResolverShape)>>>,
}

/// Local `const X = { ... }`, `const Y = queryMixin({...})` and
/// `const f = (…) => {}` bindings.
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
      let wanted = matches!(
        value.kind(),
        "object" | "call_expression" | "arrow_function" | "function" | "function_expression"
      );
      if name.kind() == "identifier" && wanted {
        out.entry(node_text(name, source)).or_insert(value);
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(child) = node.named_child(i) {
      collect_local_objects_walk(child, source, out);
    }
  }
}

/// `module.exports = …` / `export default …` — the right-hand side, whatever
/// its kind. `module.exports.x = …` is not a module export.
pub(crate) fn exported_value<'a>(root: TsNode<'a>, source: &str) -> Option<TsNode<'a>> {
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
        return Some(right);
      }
      "export_statement" => {
        if let Some(value) = child.child_by_field_name("value") {
          return Some(value);
        }
      }
      _ => {}
    }
  }
  None
}

fn shape_from_value<'a>(value: TsNode<'a>, ctx: &FileCtx<'a>, depth: usize) -> ModuleShape {
  let value = unwrap_expr(value);
  match value.kind() {
    "object" => ModuleShape {
      fields: parse_fields(value, ctx),
      namespaces: namespace_defs(value, ctx),
    },
    "call_expression" => {
      let Some(name) = callee_name(value, ctx.source) else {
        return ModuleShape::default();
      };
      let Some(kind) = MixinKind::from_callee(&name) else {
        return ModuleShape::default();
      };
      match mixin_namespace(value, kind, ctx) {
        Some(namespace) => ModuleShape {
          fields: Vec::new(),
          namespaces: vec![namespace],
        },
        None => ModuleShape::default(),
      }
    }
    "identifier" => {
      if depth >= 2 {
        return ModuleShape::default();
      }
      let name = node_text(value, ctx.source);
      match ctx.locals.get(&name) {
        Some(bound) => shape_from_value(*bound, ctx, depth + 1),
        None => ModuleShape::default(),
      }
    }
    _ => ModuleShape::default(),
  }
}

/// Resolver shapes of a module's default-export object members, so a field
/// whose value is `import job from './job'` can inherit `job`'s `subscribe`.
fn object_member_shapes<'a>(object: TsNode<'a>, ctx: &FileCtx<'a>) -> Vec<(String, ResolverShape)> {
  let mut out = Vec::new();
  for i in 0..object.named_child_count() {
    let Some(child) = object.named_child(i) else {
      continue;
    };
    if child.kind() != "pair" {
      continue;
    }
    let (Some(key), Some(value)) = (field_key(child, ctx), child.child_by_field_name("value"))
    else {
      continue;
    };
    let line = line_number(child.start_position().row);
    let shape = match key.as_str() {
      "resolve" => resolve_member_shape(value, ctx),
      "subscribe" => subscription_shape(value, ctx, line),
      _ => None,
    };
    if let Some(shape) = shape {
      out.push((key, shape));
    }
  }
  out
}

/// Per-file shapes plus barrel/re-export following.
pub(crate) struct ModuleIndex {
  shapes: HashMap<String, ModuleShape>,
  members: HashMap<String, Vec<(String, ResolverShape)>>,
  facts: ParsedFacts,
  indexed_files: HashSet<String>,
}

impl ModuleIndex {
  pub(crate) fn build(
    parsed: &[(String, String, tree_sitter::Tree)],
    facts: ParsedFacts,
    indexed_files: &HashSet<String>,
  ) -> Self {
    let mut index = Self {
      shapes: HashMap::new(),
      members: HashMap::new(),
      facts,
      indexed_files: indexed_files.clone(),
    };
    // Members first: cross-file field values (subscription descriptors) need
    // them, and they never look across files themselves.
    for (file, source, tree) in parsed {
      if is_test_path(file) {
        continue;
      }
      let root = tree.root_node();
      let locals = collect_local_objects(root, source);
      let ctx = FileCtx {
        source,
        file_path: file,
        locals: &locals,
        facts: &index.facts,
        members: None,
      };
      let Some(object) = exported_value(root, source)
        .map(|value| unwrap_export_value(value, &locals, source))
        .filter(|value| value.kind() == "object")
      else {
        continue;
      };
      let members = object_member_shapes(object, &ctx);
      if !members.is_empty() {
        index.members.insert(file.clone(), members);
      }
    }
    // Then module shapes, with cross-file lookups enabled.
    let ModuleIndex {
      shapes,
      members,
      facts,
      indexed_files,
    } = &mut index;
    for (file, source, tree) in parsed {
      if is_test_path(file) {
        continue;
      }
      let root = tree.root_node();
      let locals = collect_local_objects(root, source);
      let ctx = FileCtx {
        source,
        file_path: file,
        locals: &locals,
        facts,
        members: Some(members),
      };
      let shape = match exported_value(root, source) {
        Some(value) => shape_from_value(value, &ctx, 0),
        None => ModuleShape::default(),
      };
      if !shape.fields.is_empty() || !shape.namespaces.is_empty() {
        shapes.insert(file.clone(), shape);
      }
    }
    let _ = indexed_files;
    index
  }

  /// The shape of a module, following `module.exports = require('./x')`,
  /// default-export aliases and re-exports (visited set, depth ≤ 4).
  pub(crate) fn shape(&self, file: &str) -> ModuleShape {
    let mut visited = HashSet::new();
    self.shape_inner(file, 0, &mut visited)
  }

  fn shape_inner(&self, file: &str, depth: usize, visited: &mut HashSet<String>) -> ModuleShape {
    if depth > MAX_BARREL_DEPTH || !visited.insert(file.to_owned()) {
      return ModuleShape::default();
    }
    let Some(facts) = self.facts.file(file) else {
      return ModuleShape::default();
    };
    if let Some(spec) = facts.barrel.as_deref() {
      if let Some(target) = resolve_relative_file(file, spec, &self.indexed_files) {
        let mut branch = visited.clone();
        return self.shape_inner(&target, depth + 1, &mut branch);
      }
    }
    let mut shape = self.shapes.get(file).cloned().unwrap_or_default();
    if shape.fields.is_empty() && shape.namespaces.is_empty() {
      if let ExportKind::Alias(symbol) = &facts.export {
        if let Some(binding) = facts.imports.get(symbol) {
          if let Some(target) = resolve_relative_file(file, &binding.spec, &self.indexed_files) {
            let mut branch = visited.clone();
            shape = self.shape_inner(&target, depth + 1, &mut branch);
          }
        }
      }
    }
    for reexport in &facts.reexports {
      let Some(target) = resolve_relative_file(file, &reexport.spec, &self.indexed_files) else {
        continue;
      };
      let mut branch = visited.clone();
      let mut merged = self.shape_inner(&target, depth + 1, &mut branch);
      if reexport.imported == "*" {
        shape.fields.extend(merged.fields);
        shape.namespaces.extend(merged.namespaces);
        continue;
      }
      for mut field in merged.fields.drain(..) {
        if field.name == reexport.imported {
          field.name = reexport.local.clone();
          shape.fields.push(field);
        }
      }
      for mut namespace in merged.namespaces.drain(..) {
        if namespace.name == reexport.imported {
          namespace.name = reexport.local.clone();
          shape.namespaces.push(namespace);
        }
      }
    }
    shape
  }

  pub(crate) fn shape_for_spec(&self, from_file: &str, spec: &str) -> Option<ModuleShape> {
    let target = resolve_relative_file(from_file, spec, &self.indexed_files)?;
    Some(self.shape(&target))
  }
}

fn unwrap_export_value<'a>(
  value: TsNode<'a>,
  locals: &HashMap<String, TsNode<'a>>,
  source: &str,
) -> TsNode<'a> {
  let value = unwrap_expr(value);
  if value.kind() != "identifier" {
    return value;
  }
  locals
    .get(&node_text(value, source))
    .copied()
    .unwrap_or(value)
}

/// Find `new GraphQLObjectType({ name: 'Query', fields: {...} })` roots.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_roots(
  node: TsNode,
  source: &str,
  file_path: &str,
  modules: &ModuleIndex,
  resolver: &HandlerResolver,
  locals: &HashMap<String, TsNode>,
  out: &mut GraphqlJsOutput,
) {
  if is_test_path(file_path) {
    return;
  }
  if node.kind() == "new_expression" {
    if let Some((op_type, fields_node)) = graphql_object_type(node, source) {
      let ctx = FileCtx {
        source,
        file_path,
        locals,
        facts: &modules.facts,
        members: Some(&modules.members),
      };
      for def in parse_fields(fields_node, &ctx) {
        emit_field(&op_type, &def, modules, resolver, out);
      }
      for namespace in namespace_defs(fields_node, &ctx) {
        if namespace.kind.op_type() == op_type {
          emit_namespace(&op_type, &namespace, modules, resolver, out);
        }
      }
      for spec in spread_requires(fields_node, source) {
        let Some(shape) = modules.shape_for_spec(file_path, &spec) else {
          continue;
        };
        for def in shape.fields {
          emit_field(&op_type, &def, modules, resolver, out);
        }
        for namespace in shape.namespaces {
          if namespace.kind.op_type() == op_type {
            emit_namespace(&op_type, &namespace, modules, resolver, out);
          }
        }
      }
    }
  }
  for i in 0..node.named_child_count() {
    if let Some(child) = node.named_child(i) {
      collect_roots(child, source, file_path, modules, resolver, locals, out);
    }
  }
}

fn emit_field(
  op_type: &str,
  def: &FieldDef,
  modules: &ModuleIndex,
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
  for target in &def.resolvers {
    emit_resolves(
      &gql_id,
      op_type,
      &def.name,
      target,
      &def.file_path,
      resolver,
      out,
    );
  }
  if let Some(mixin) = &def.mixin {
    emit_mixin(
      &gql_id,
      op_type,
      &def.name,
      mixin,
      &def.file_path,
      modules,
      resolver,
      out,
    );
  }
}

/// Root operation of a namespaced mixin: the namespace is the `gql` node, the
/// nested explicit resolvers (`extensions`) are attached to it.
fn emit_namespace(
  op_type: &str,
  namespace: &NamespaceDef,
  modules: &ModuleIndex,
  resolver: &HandlerResolver,
  out: &mut GraphqlJsOutput,
) {
  let qualifier = format!("{op_type}.{}", namespace.name);
  let gql_id = format!("gql:{qualifier}");
  push_file_node(&mut out.nodes, &namespace.file_path);
  if !out.nodes.iter().any(|n| n.id == gql_id) {
    out.nodes.push(Node {
      id: gql_id.clone(),
      kind: "gql".to_owned(),
      name: Some(qualifier),
      path: Some(namespace.file_path.clone()),
      line: Some(namespace.line),
    });
  }
  let file_id = format!("file:{}", namespace.file_path);
  if !out
    .edges
    .iter()
    .any(|e| e.kind == "DEFINES" && e.src == file_id && e.dst == gql_id)
  {
    out.edges.push(
      Edge::new(file_id, gql_id.clone(), "DEFINES", SCHEMA_CONFIDENCE)
        .observed(&namespace.file_path, namespace.line),
    );
  }
  for target in &namespace.resolvers {
    emit_resolves(
      &gql_id,
      op_type,
      &namespace.name,
      target,
      &namespace.file_path,
      resolver,
      out,
    );
  }
  emit_mixin(
    &gql_id,
    op_type,
    &namespace.name,
    &namespace.mixin,
    &namespace.file_path,
    modules,
    resolver,
    out,
  );
}

/// One child of a mixin container: a generated CRUD name, an explicit
/// `extensions` member, or a field from a `...require` spread.
struct Leaf {
  name: String,
  file_path: String,
  line: u32,
  /// True when the mixin generates this name (`get`/`list`/…): only those get a
  /// P-38 data edge, never an extension-only field.
  generated: bool,
  resolvers: Vec<ResolverTarget>,
}

/// Nested fields of a mixin (P-37 root stays the only root): literal inner
/// containers, then the generated CRUD picks, explicit `extensions` and
/// `...require` spread fields. The root keeps its aggregate `RESOLVES`; leaves
/// get precise per-field edges.
#[allow(clippy::too_many_arguments)]
fn emit_mixin(
  parent_id: &str,
  op_type: &str,
  root_name: &str,
  mixin: &MixinFields,
  declaring_file: &str,
  modules: &ModuleIndex,
  resolver: &HandlerResolver,
  out: &mut GraphqlJsOutput,
) {
  let _ = root_name;
  let mut parent = parent_id.to_owned();
  if let Some((name, line)) = &mixin.namespace {
    parent = push_child(&parent, op_type, name, declaring_file, *line, out);
  }
  if let Some((name, line)) = &mixin.scope {
    parent = push_child(&parent, op_type, name, declaring_file, *line, out);
  }

  let spread_fields = expand_extension_spreads(mixin, declaring_file, modules);
  // Canonical order: the mixin's generated picks, then `extensions` in source
  // order, then spread fields. One node per name; a name that is both
  // generated and extended keeps the generated position but the extension
  // resolvers (they overwrite the field while the schema is assembled).
  let generated = generated_names(op_type, &mixin.picks, mixin.line);
  let mut leaves: Vec<Leaf> = generated
    .iter()
    .map(|(name, line)| Leaf {
      name: name.clone(),
      file_path: declaring_file.to_owned(),
      line: *line,
      generated: true,
      resolvers: Vec::new(),
    })
    .collect();
  for field in mixin.extensions.iter().chain(spread_fields.iter()) {
    if let Some(leaf) = leaves.iter_mut().find(|leaf| leaf.name == field.name) {
      leaf.resolvers.extend(field.resolvers.iter().cloned());
      continue;
    }
    leaves.push(Leaf {
      name: field.name.clone(),
      file_path: field.file_path.clone(),
      line: field.line,
      generated: false,
      resolvers: field.resolvers.clone(),
    });
  }

  let model = p38::resolve_mixin_model(mixin.type_ref.as_ref(), declaring_file, &modules.facts);

  for leaf in &leaves {
    let id = push_child(
      &parent,
      op_type,
      &leaf.name,
      &leaf.file_path,
      leaf.line,
      out,
    );
    if leaf.generated {
      if let Some(model) = &model {
        emit_crud_data_edge(
          &id,
          &leaf.name,
          model,
          declaring_file,
          leaf.line,
          resolver,
          out,
        );
      }
    }
    for target in &leaf.resolvers {
      emit_leaf_resolves(&id, target, &leaf.file_path, resolver, out);
    }
  }
}

/// The mixin's own generated names, in the helper's insertion order. Unknown
/// picks emit nothing: the set cannot be proven.
fn generated_names(op_type: &str, picks: &PicksState, call_line: u32) -> Vec<(String, u32)> {
  let (allowed, defaults): (&[&str], &[&str]) = match op_type {
    "Query" => (&["get", "list", "getDistinctByRegex"], &["get", "list"]),
    "Mutation" => (
      &[
        "create",
        "replace",
        "createOrReplace",
        "createOrMerge",
        "merge",
        "remove",
      ],
      &[
        "create",
        "replace",
        "createOrReplace",
        "createOrMerge",
        "merge",
        "remove",
      ],
    ),
    _ => return Vec::new(),
  };
  match picks {
    PicksState::Default => defaults
      .iter()
      .map(|name| ((*name).to_owned(), call_line))
      .collect(),
    PicksState::Explicit(items) => items
      .iter()
      .filter(|(name, _)| allowed.contains(&name.as_str()))
      .map(|(name, line)| (name.clone(), *line))
      .collect(),
    PicksState::Unknown => Vec::new(),
  }
}

/// `...require('./x')` inside `extensions`: the target module's fields, with
/// their own file and resolvers (a barrel is followed by `shape_for_spec`).
fn expand_extension_spreads(
  mixin: &MixinFields,
  declaring_file: &str,
  modules: &ModuleIndex,
) -> Vec<FieldDef> {
  let mut out = Vec::new();
  for spread in &mixin.spreads {
    let Some(shape) = modules.shape_for_spec(declaring_file, &spread.spec) else {
      continue;
    };
    for mut field in shape.fields {
      // The spread is the evidence when the target field carries no line.
      if field.line == 0 {
        field.line = spread.line;
      }
      if !out
        .iter()
        .any(|existing: &FieldDef| existing.name == field.name)
      {
        out.push(field);
      }
    }
  }
  out
}

/// A node + `DEFINES` (0.85) + parent `CONTAINS` (0.90), deduped by id/edge.
fn push_child(
  parent_id: &str,
  op_type: &str,
  name: &str,
  file_path: &str,
  line: u32,
  out: &mut GraphqlJsOutput,
) -> String {
  let id = format!("{parent_id}.{name}");
  push_file_node(&mut out.nodes, file_path);
  if !out.nodes.iter().any(|node| node.id == id) {
    out.nodes.push(Node {
      id: id.clone(),
      kind: "gql".to_owned(),
      name: Some(id.trim_start_matches("gql:").to_owned()),
      path: Some(file_path.to_owned()),
      line: Some(line),
    });
  }
  let file_id = format!("file:{file_path}");
  if !out
    .edges
    .iter()
    .any(|edge| edge.kind == "DEFINES" && edge.src == file_id && edge.dst == id)
  {
    out
      .edges
      .push(Edge::new(file_id, id.clone(), "DEFINES", SCHEMA_CONFIDENCE).observed(file_path, line));
  }
  if !out
    .edges
    .iter()
    .any(|edge| edge.kind == "CONTAINS" && edge.src == parent_id && edge.dst == id)
  {
    out.edges.push(
      Edge::new(
        parent_id.to_owned(),
        id.clone(),
        "CONTAINS",
        CONTAINS_CONFIDENCE,
      )
      .observed(file_path, line),
    );
  }
  let _ = op_type;
  id
}

/// P-38: the generated CRUD leaf reads or writes the service's collection.
#[allow(clippy::too_many_arguments)]
fn emit_crud_data_edge(
  leaf_id: &str,
  field_name: &str,
  model: &p38::P38Model,
  declaring_file: &str,
  line: u32,
  resolver: &HandlerResolver,
  out: &mut GraphqlJsOutput,
) {
  let kind = match field_name {
    "get" | "list" | "getDistinctByRegex" => "READS",
    _ => "WRITES",
  };
  let dst = format!("collection:{}", model.collection);
  if !out
    .edges
    .iter()
    .any(|edge| edge.src == leaf_id && edge.dst == dst)
  {
    out.edges.push(
      Edge::new(leaf_id.to_owned(), dst, kind, model.confidence).observed(declaring_file, line),
    );
  }
  // Only a method the class *declares* gets RESOLVES; inherited CRUD methods
  // stay data-only (ADR-035, D-4).
  let Some((service_file, class_name)) = &model.service else {
    return;
  };
  let class_method = format!("{class_name}.{field_name}");
  if !resolver.has_id(service_file, &class_method) {
    return;
  }
  let fn_id = format!("fn:{service_file}#{class_method}");
  if !out
    .edges
    .iter()
    .any(|edge| edge.kind == "RESOLVES" && edge.src == leaf_id && edge.dst == fn_id)
  {
    out.edges.push(
      Edge::new(
        leaf_id.to_owned(),
        fn_id,
        "RESOLVES",
        SERVICE_RESOLVE_CONFIDENCE,
      )
      .observed(declaring_file, line),
    );
  }
}

/// `RESOLVES` for a nested leaf: the explicit extension resolver that serves it.
fn emit_leaf_resolves(
  leaf_id: &str,
  target: &ResolverTarget,
  file_path: &str,
  resolver: &HandlerResolver,
  out: &mut GraphqlJsOutput,
) {
  let (fn_id, line) = match target {
    ResolverTarget::NewFn { id, name, line, .. } => {
      if !out.nodes.iter().any(|node| node.id == *id) {
        out.nodes.push(Node {
          id: id.clone(),
          kind: "fn".to_owned(),
          name: Some(name.clone()),
          path: Some(file_path.to_owned()),
          line: Some(*line),
        });
      }
      (id.clone(), *line)
    }
    ResolverTarget::Identifier {
      name, line, file, ..
    } => {
      let Some(id) = resolver.resolve(file, name) else {
        return;
      };
      (id, *line)
    }
  };
  push_resolves_edge(
    &mut out.nodes,
    &mut out.edges,
    leaf_id,
    leaf_id.trim_start_matches("gql:"),
    &fn_id,
    file_path,
    line,
    target.confidence(),
  );
}

#[allow(clippy::too_many_arguments)]
fn emit_resolves(
  gql_id: &str,
  op_type: &str,
  op_name: &str,
  target: &ResolverTarget,
  file_path: &str,
  resolver: &HandlerResolver,
  out: &mut GraphqlJsOutput,
) {
  let (fn_id, line) = match target {
    ResolverTarget::NewFn { id, name, line, .. } => {
      if !out.nodes.iter().any(|n| n.id == *id) {
        out.nodes.push(Node {
          id: id.clone(),
          kind: "fn".to_owned(),
          name: Some(name.clone()),
          path: Some(file_path.to_owned()),
          line: Some(*line),
        });
      }
      (id.clone(), *line)
    }
    ResolverTarget::Identifier {
      name, line, file, ..
    } => {
      let Some(id) = resolver.resolve(file, name) else {
        return;
      };
      (id, *line)
    }
  };
  debug_assert_eq!(gql_id, format!("gql:{op_type}.{op_name}"));
  push_resolves_with(
    &mut out.nodes,
    &mut out.edges,
    op_type,
    op_name,
    &fn_id,
    file_path,
    line,
    target.confidence(),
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

fn parse_fields(object: TsNode, ctx: &FileCtx) -> Vec<FieldDef> {
  if object.kind() != "object" {
    return Vec::new();
  }
  let mut out = Vec::new();
  for i in 0..object.named_child_count() {
    let Some(child) = object.named_child(i) else {
      continue;
    };
    if let Some(def) = field_def_from_member(child, ctx) {
      out.push(def);
    }
  }
  out
}

/// One `key: value` / `key` member of a fields object.
fn field_def_from_member(child: TsNode, ctx: &FileCtx) -> Option<FieldDef> {
  let (name, value, line) = match child.kind() {
    "pair" => {
      let name = field_key(child, ctx)?;
      let value = child.child_by_field_name("value")?;
      (name, value, line_number(child.start_position().row))
    }
    "shorthand_property_identifier" => {
      let name = node_text(child, ctx.source);
      if name.is_empty() {
        return None;
      }
      let line = line_number(child.start_position().row);
      let value = ctx
        .locals
        .get(&name)
        .filter(|object| object.kind() == "object")
        .copied()
        .unwrap_or(child);
      (name, value, line)
    }
    _ => return None,
  };
  let resolvers = resolver_targets_for_field(value, &name, ctx, line);
  let mixin = mixin_alias_fields(value, ctx);
  Some(FieldDef {
    name,
    file_path: ctx.file_path.to_owned(),
    line,
    resolvers,
    mixin,
  })
}

/// `extensions: { … }` of a mixin: field members plus `...require` spreads.
fn parse_extension_fields(
  object: TsNode,
  ctx: &FileCtx,
  fields: &mut Vec<FieldDef>,
  spreads: &mut Vec<ExtensionSpread>,
) {
  if object.kind() != "object" {
    return;
  }
  for i in 0..object.named_child_count() {
    let Some(child) = object.named_child(i) else {
      continue;
    };
    if child.kind() != "spread_element" {
      if let Some(def) = field_def_from_member(child, ctx) {
        fields.push(def);
      }
      continue;
    }
    let Some(inner) = child.named_child(0) else {
      continue;
    };
    let inner = unwrap_expr(inner);
    if let Some(spec) = require_call_spec(inner, ctx.source) {
      spreads.push(ExtensionSpread {
        spec,
        line: line_number(child.start_position().row),
      });
      continue;
    }
    // `...someLocalObject`: expand the local object literal now; anything else
    // (an imported object, a computed value) contributes nothing (false negative).
    if inner.kind() == "identifier" {
      let name = node_text(inner, ctx.source);
      if let Some(bound) = ctx
        .locals
        .get(&name)
        .filter(|bound| bound.kind() == "object")
      {
        parse_extension_fields(*bound, ctx, fields, spreads);
      }
    }
  }
}

/// `NS.KEY` / `KEY` computed keys, resolved through enum and const tables.
fn field_key(pair: TsNode, ctx: &FileCtx) -> Option<String> {
  let key = pair.child_by_field_name("key")?;
  match key.kind() {
    "identifier" | "property_identifier" => {
      let text = node_text(key, ctx.source);
      (!text.is_empty()).then_some(text)
    }
    "string" => string_literal_text(key, ctx.source),
    "computed_property_name" => {
      let inner = key.named_child(0)?;
      resolve_key_expr(inner, ctx)
    }
    _ => None,
  }
}

fn resolve_key_expr(node: TsNode, ctx: &FileCtx) -> Option<String> {
  let node = unwrap_expr(node);
  match node.kind() {
    "string" => string_literal_text(node, ctx.source),
    "member_expression" => {
      let (Some(object), Some(property)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("property"),
      ) else {
        return None;
      };
      if object.kind() != "identifier" {
        return None;
      }
      table_value(
        ctx,
        &node_text(object, ctx.source),
        &node_text(property, ctx.source),
      )
    }
    "identifier" => {
      let name = node_text(node, ctx.source);
      ctx
        .facts
        .file(ctx.file_path)?
        .consts
        .get(&name)
        .map(|value| value.clone())
    }
    _ => None,
  }
}

fn table_value(ctx: &FileCtx, table_name: &str, key: &str) -> Option<String> {
  let facts = ctx.facts;
  let local = facts.file(ctx.file_path)?;
  if let Some(value) = local
    .tables
    .get(table_name)
    .and_then(|table| table.get(key))
  {
    return Some(value.clone());
  }
  if let Some(binding) = local.imports.get(table_name) {
    if let Some(target) = facts.resolve_spec(ctx.file_path, &binding.spec) {
      if let Some(value) = facts
        .file(&target)
        .and_then(|file| file.tables.get(&binding.name))
        .and_then(|table| table.get(key))
      {
        return Some(value.clone());
      }
    }
  }
  // Global fallback only when the name is unambiguous.
  let mut found: Option<&String> = None;
  let mut count = 0;
  for file in facts.files.values() {
    if let Some(table) = file.tables.get(table_name) {
      count += 1;
      found = table.get(key);
    }
  }
  if count == 1 {
    found.cloned()
  } else {
    None
  }
}

fn resolver_targets_for_field(
  value: TsNode,
  field: &str,
  ctx: &FileCtx,
  field_line: u32,
) -> Vec<ResolverTarget> {
  if let Some((shape, file_path)) = cross_file_shape(value, ctx) {
    return vec![shape.instantiate(field, &file_path)];
  }
  // `activityLog: queries.activityLog` — the v0.9.4 alias form keeps the
  // mixin's `commonResolve` *and* the explicit `extensions` resolvers, exactly
  // like the spread form.
  if let Some(targets) = mixin_alias_targets(value, ctx) {
    return targets;
  }
  resolver_shape_from_value(value, ctx, field_line)
    .map(|shape| vec![shape.instantiate(field, ctx.file_path)])
    .unwrap_or_default()
}

/// A field whose value is a member of a local schema-mixin result.
fn mixin_alias_targets(value: TsNode, ctx: &FileCtx) -> Option<Vec<ResolverTarget>> {
  let value = unwrap_expr(value);
  if value.kind() != "member_expression" {
    return None;
  }
  let object = value.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let bound = *ctx.locals.get(&node_text(object, ctx.source))?;
  if bound.kind() != "call_expression" {
    return None;
  }
  let mixin = callee_name(bound, ctx.source)?;
  if !SCHEMA_MIXINS.contains(&mixin.as_str()) {
    return None;
  }
  let options = bound.child_by_field_name("arguments")?.named_child(0)?;
  if options.kind() != "object" {
    return None;
  }
  let mut targets = Vec::new();
  if let Some(target) = common_resolve_target(options, ctx) {
    targets.push(target);
  }
  if let Some(extensions) = object_value(options, ctx.source, "extensions") {
    for def in parse_fields(extensions, ctx) {
      targets.extend(def.resolvers);
    }
  }
  dedupe_resolvers(&mut targets);
  (!targets.is_empty()).then_some(targets)
}

/// A field whose value is an imported module (`{ [SUBSCRIPTIONS.JOB]: job }`):
/// the imported module's default-export object declares the resolver.
fn cross_file_shape<'a>(value: TsNode<'a>, ctx: &FileCtx<'a>) -> Option<(ResolverShape, String)> {
  let members = ctx.members?;
  let value = unwrap_expr(value);
  if !matches!(value.kind(), "identifier" | "shorthand_property_identifier") {
    return None;
  }
  let name = node_text(value, ctx.source);
  let facts = ctx.facts.file(ctx.file_path)?;
  let binding = facts.imports.get(&name)?;
  let target = ctx.facts.resolve_spec(ctx.file_path, &binding.spec)?;
  let target_facts = ctx.facts.file(&target)?;
  if target_facts.export != ExportKind::Object {
    return None;
  }
  let shapes = members.get(&target)?;
  let shape = shapes
    .iter()
    .find(|(key, _)| key == "resolve")
    .or_else(|| shapes.iter().find(|(key, _)| key == "subscribe"))
    .map(|(_, shape)| shape.clone())?;
  Some((shape, target))
}

fn resolver_shape_from_value(
  value: TsNode,
  ctx: &FileCtx,
  field_line: u32,
) -> Option<ResolverShape> {
  let value = unwrap_expr(value);
  if value.kind() == "object" {
    if let Some(shape) = resolve_member_shape(value, ctx) {
      return Some(shape);
    }
    if let Some((member, line)) = object_member(value, ctx.source, "subscribe") {
      return subscription_shape(member, ctx, line);
    }
    return None;
  }
  resolver_shape_from_expr(value, ctx, field_line, RESOLVER_CONFIDENCE)
}

/// The `resolve` member of a field descriptor object.
fn resolve_member_shape(object: TsNode, ctx: &FileCtx) -> Option<ResolverShape> {
  let (member, line) = object_member(object, ctx.source, "resolve")?;
  match member.kind() {
    "method_definition" => Some(ResolverShape::Keyed {
      key: "resolve".to_owned(),
      line,
      confidence: RESOLVER_CONFIDENCE,
    }),
    _ => match resolver_shape_from_expr(member, ctx, line, RESOLVER_CONFIDENCE) {
      Some(ResolverShape::Field { line, confidence }) => Some(ResolverShape::Keyed {
        key: "resolve".to_owned(),
        line,
        confidence,
      }),
      other => other,
    },
  }
}

/// `subscribe` is the subscription's resolver. Only *named* targets are used —
/// never a synthetic `<field>.subscribe` node.
fn subscription_shape(value: TsNode, ctx: &FileCtx, line: u32) -> Option<ResolverShape> {
  match value.kind() {
    "identifier" | "shorthand_property_identifier" | "member_expression" => {
      resolver_shape_from_expr(value, ctx, line, RESOLVER_CONFIDENCE)
    }
    "call_expression" => {
      let callee = callee_name(value, ctx.source)?;
      if callee == "withFilter" {
        let args = value.child_by_field_name("arguments")?;
        let mut last = None;
        for i in 0..args.named_child_count() {
          let Some(arg) = args.named_child(i) else {
            continue;
          };
          if arg.kind() == "identifier" {
            last = Some((
              node_text(arg, ctx.source),
              line_number(arg.start_position().row),
            ));
          }
        }
        return last.map(|(name, line)| ResolverShape::Named {
          name,
          line,
          confidence: SUBSCRIPTION_FILTER_CONFIDENCE,
        });
      }
      resolver_shape_from_expr(value, ctx, line, RESOLVER_CONFIDENCE)
    }
    // An inline iterator factory has no stable name to point at.
    _ => None,
  }
}

fn resolver_shape_from_expr(
  value: TsNode,
  ctx: &FileCtx,
  line: u32,
  confidence: f32,
) -> Option<ResolverShape> {
  match value.kind() {
    "identifier" | "shorthand_property_identifier" => {
      let name = node_text(value, ctx.source);
      (!name.is_empty()).then_some(ResolverShape::Named {
        name,
        line,
        confidence,
      })
    }
    "arrow_function" | "function" | "function_expression" => {
      Some(ResolverShape::Field { line, confidence })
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
      let bound = ctx.locals.get(&node_text(object, ctx.source))?;
      if bound.kind() != "call_expression" {
        return None;
      }
      let mixin = callee_name(*bound, ctx.source)?;
      if !SCHEMA_MIXINS.contains(&mixin.as_str()) {
        return None;
      }
      let args = bound.child_by_field_name("arguments")?;
      let options = args.named_child(0)?;
      if options.kind() != "object" {
        return None;
      }
      let (common, common_line) = object_member(options, ctx.source, "commonResolve")?;
      if !matches!(
        common.kind(),
        "arrow_function" | "function" | "function_expression" | "method_definition"
      ) {
        return None;
      }
      Some(ResolverShape::LocalFn {
        name: "commonResolve".to_owned(),
        line: common_line,
        confidence,
      })
    }
    // `resolve: buildOrgRolesResolver({...})` — a factory call. The result must
    // be callable, so the factory is the node that implements the resolver and
    // carries the closure's CALLS.
    "call_expression" => {
      // `getChildrenByFilteredParentQuery({ serviceType: XService,
      // methodName: 'getCreators' })` dispatches `service[methodName]` inside
      // the helper. The concrete resolver is `XService.getCreators`.
      if let Some(args) = value.child_by_field_name("arguments") {
        if let Some(options) = args.named_child(0) {
          if options.kind() == "object" {
            let service = object_ident(options, ctx.source, "serviceType");
            let method = object_literal(options, ctx.source, "methodName");
            if let (Some(service), Some(method)) = (service, method) {
              return Some(ResolverShape::Named {
                name: format!("{service}.{method}"),
                line,
                confidence,
              });
            }
          }
        }
      }
      let name = callee_name(value, ctx.source)?;
      Some(ResolverShape::Named {
        name,
        line,
        confidence,
      })
    }
    _ => None,
  }
}

fn new_resolver(name: &str, file_path: &str, line: u32, confidence: f32) -> ResolverTarget {
  ResolverTarget::NewFn {
    id: format!("fn:{file_path}#{name}"),
    name: name.to_owned(),
    line,
    confidence,
  }
}

/// `...queryMixin({ … })` / `...mutationsMixin({ … })` spreads inside a fields
/// object. Each one is a root operation, never a set of root fields.
fn namespace_defs(object: TsNode, ctx: &FileCtx) -> Vec<NamespaceDef> {
  let mut out = Vec::new();
  for i in 0..object.named_child_count() {
    let Some(child) = object.named_child(i) else {
      continue;
    };
    if child.kind() != "spread_element" {
      continue;
    }
    let Some(inner) = child.named_child(0) else {
      continue;
    };
    let Some(call) = spread_call(inner) else {
      continue;
    };
    let Some(callee) = callee_name(call, ctx.source) else {
      continue;
    };
    let Some(kind) = MixinKind::from_callee(&callee) else {
      continue;
    };
    if let Some(namespace) = mixin_namespace(call, kind, ctx) {
      out.push(namespace);
    }
  }
  out
}

fn spread_call(node: TsNode) -> Option<TsNode> {
  match node.kind() {
    "call_expression" => Some(node),
    "parenthesized_expression" | "as_expression" => node.named_child(0).and_then(spread_call),
    _ => None,
  }
}

/// The root field of a schema mixin: its type name, de-capitalized.
fn mixin_namespace(call: TsNode, kind: MixinKind, ctx: &FileCtx) -> Option<NamespaceDef> {
  let args = call.child_by_field_name("arguments")?;
  let options = args.named_child(0)?;
  if options.kind() != "object" {
    return None;
  }
  let name = namespace_name(options, kind, ctx)?;
  let line = line_number(call.start_position().row);
  let mut resolvers = Vec::new();
  if let Some(target) = common_resolve_target(options, ctx) {
    resolvers.push(target);
  }
  if let Some(extensions) = object_value(options, ctx.source, "extensions") {
    for def in parse_fields(extensions, ctx) {
      resolvers.extend(def.resolvers);
    }
  }
  dedupe_resolvers(&mut resolvers);
  Some(NamespaceDef {
    name,
    file_path: ctx.file_path.to_owned(),
    line,
    kind,
    resolvers,
    mixin: mixin_fields(options, kind, ctx, line),
  })
}

/// The mixin's nested fields: picks state, extensions, require spreads, the
/// literal inner containers and the `type:` descriptor P-38 resolves.
fn mixin_fields(options: TsNode, kind: MixinKind, ctx: &FileCtx, line: u32) -> MixinFields {
  let picks = picks_state(options, kind, ctx);
  let mut extensions = Vec::new();
  let mut spreads = Vec::new();
  if let Some(object) = object_value(options, ctx.source, "extensions") {
    parse_extension_fields(object, ctx, &mut extensions, &mut spreads);
  }
  let namespace = match kind {
    MixinKind::Mutation => object_member(options, ctx.source, "namespace")
      .filter(|(value, _)| value.kind() == "string")
      .and_then(|(value, member_line)| {
        string_literal_text(value, ctx.source)
          .filter(|name| !name.is_empty())
          .map(|name| (name, member_line))
      }),
    MixinKind::Query => None,
  };
  let scope = match kind {
    MixinKind::Query => object_literal(options, ctx.source, "scope")
      .filter(|scope| !scope.is_empty())
      .and_then(|_| type_display_name(options, ctx))
      .map(|name| (decapitalize(&name), line)),
    MixinKind::Mutation => None,
  };
  MixinFields {
    picks,
    extensions,
    spreads,
    namespace,
    scope,
    line,
    type_ref: mixin_type_ref(options, ctx),
  }
}

fn picks_state(options: TsNode, kind: MixinKind, ctx: &FileCtx) -> PicksState {
  let key = match kind {
    MixinKind::Query => "pickedQueries",
    MixinKind::Mutation => "pickedMutations",
  };
  let Some(value) = object_value(options, ctx.source, key) else {
    return PicksState::Default;
  };
  let value = unwrap_expr(value);
  if value.kind() != "array" {
    return PicksState::Unknown;
  }
  let mut picks = Vec::new();
  for i in 0..value.named_child_count() {
    let Some(item) = value.named_child(i) else {
      continue;
    };
    let Some(name) = string_literal_text(item, ctx.source) else {
      return PicksState::Unknown;
    };
    picks.push((name, line_number(item.start_position().row)));
  }
  PicksState::Explicit(picks)
}

/// The mixin's `type:` expression: an identifier, a factory call or an inline
/// object type. P-38 re-resolves it against the owned facts.
fn mixin_type_ref(options: TsNode, ctx: &FileCtx) -> Option<TypeRef> {
  let value = unwrap_expr(object_value(options, ctx.source, "type")?);
  match value.kind() {
    "identifier" => Some(TypeRef::Ident(node_text(value, ctx.source))),
    "call_expression" => {
      let callee = callee_name(value, ctx.source)?;
      let model_arg = value
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(1))
        .filter(|arg| arg.kind() == "identifier")
        .map(|arg| node_text(arg, ctx.source));
      let type_name = ctx
        .facts
        .inline_factory_type_name(ctx.file_path, value, ctx.source);
      Some(TypeRef::Factory {
        callee,
        model_arg,
        type_name,
      })
    }
    _ => None,
  }
}

/// `queries.activityLog` → the local `queryMixin({…})` that built it.
fn mixin_options_from_alias<'a>(
  value: TsNode<'a>,
  ctx: &FileCtx<'a>,
) -> Option<(TsNode<'a>, MixinKind, u32)> {
  let value = unwrap_expr(value);
  if value.kind() != "member_expression" {
    return None;
  }
  let object = value.child_by_field_name("object")?;
  if object.kind() != "identifier" {
    return None;
  }
  let bound = *ctx.locals.get(&node_text(object, ctx.source))?;
  if bound.kind() != "call_expression" {
    return None;
  }
  let callee = callee_name(bound, ctx.source)?;
  let kind = MixinKind::from_callee(&callee)?;
  let options = bound.child_by_field_name("arguments")?.named_child(0)?;
  if options.kind() != "object" {
    return None;
  }
  Some((options, kind, line_number(bound.start_position().row)))
}

fn mixin_alias_fields(value: TsNode, ctx: &FileCtx) -> Option<MixinFields> {
  let (options, kind, line) = mixin_options_from_alias(value, ctx)?;
  Some(mixin_fields(options, kind, ctx, line))
}

/// `scope`/`customTypeName`/`type` → the type's display name (before the
/// de-capitalization the namespace id uses).
fn type_display_name(options: TsNode, ctx: &FileCtx) -> Option<String> {
  let value = unwrap_expr(object_value(options, ctx.source, "type")?);
  match value.kind() {
    "new_expression" => object_type_name(value, ctx.source),
    "call_expression" => ctx
      .facts
      .inline_factory_type_name(ctx.file_path, value, ctx.source),
    "identifier" => ctx
      .facts
      .resolve_type_name(ctx.file_path, &node_text(value, ctx.source)),
    _ => None,
  }
}

/// T1–T6′: `scope` (queryMixin only) / `customTypeName` / inline object type /
/// factory / imported type declaration. Unresolved → no namespace at all
/// (false negative over false positive). `mutationsMixin` nests a `namespace`
/// *inside* the mutation object, so it is never a root name.
fn namespace_name(options: TsNode, kind: MixinKind, ctx: &FileCtx) -> Option<String> {
  if matches!(kind, MixinKind::Query) {
    if let Some(scope) = object_literal(options, ctx.source, "scope") {
      if !scope.is_empty() {
        return Some(decapitalize(&scope));
      }
    }
  }
  if let Some(custom) = object_literal(options, ctx.source, "customTypeName") {
    if !custom.is_empty() {
      return Some(decapitalize(&custom));
    }
  }
  type_display_name(options, ctx).map(|name| decapitalize(&name))
}

fn common_resolve_target(options: TsNode, ctx: &FileCtx) -> Option<ResolverTarget> {
  let (member, line) = object_member(options, ctx.source, "commonResolve")?;
  match member.kind() {
    "arrow_function" | "function" | "function_expression" | "method_definition" => Some(
      new_resolver("commonResolve", ctx.file_path, line, RESOLVER_CONFIDENCE),
    ),
    "identifier" | "shorthand_property_identifier" => {
      let name = node_text(member, ctx.source);
      let local_fn = ctx
        .locals
        .get(&name)
        .map(|bound| {
          matches!(
            bound.kind(),
            "arrow_function" | "function" | "function_expression"
          )
        })
        .unwrap_or(false);
      if local_fn || name == "commonResolve" {
        return Some(new_resolver(
          "commonResolve",
          ctx.file_path,
          line,
          RESOLVER_CONFIDENCE,
        ));
      }
      Some(ResolverTarget::Identifier {
        name,
        line,
        confidence: RESOLVER_CONFIDENCE,
        file: ctx.file_path.to_owned(),
      })
    }
    // `commonResolve: queries.commonResolve` etc. — not a declared function.
    _ => None,
  }
}

fn dedupe_resolvers(resolvers: &mut Vec<ResolverTarget>) {
  let mut seen = HashSet::new();
  resolvers.retain(|resolver| seen.insert(resolver.dedupe_key()));
}

fn spread_requires(object: TsNode, source: &str) -> Vec<String> {
  let mut out = Vec::new();
  if object.kind() != "object" {
    return out;
  }
  for i in 0..object.named_child_count() {
    let Some(child) = object.named_child(i) else {
      continue;
    };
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
