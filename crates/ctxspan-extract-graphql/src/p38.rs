//! P-38: a generated CRUD leaf (`Query.job.list`, `Mutation.job.create`) reads or
//! writes the collection of the service the GraphQL type is bound to.
//!
//! Strict proof only: `super('<Lit>')`, `super(<Model>.modelName)`,
//! `this._model = mongoose.model('<Lit>')`, and the guarded factory rules
//! (`ARCH.md` §4.2, `PO_DECISIONS.md` D-2). Anything else emits **no** data edge;
//! the leaf stays `no_data`, which is the truth. No node is ever invented: the
//! `collection:` node belongs to the Mongo extractor.
//!
//! The narrow model-name rules mirror `ctxspan-extract-mongo`
//! (`class_collection` / `model_collection_from_expr` / `resolve_model_name`);
//! keep them in sync. The crates stay independent on purpose.

use std::collections::HashSet;

use crate::graphql_js::TypeRef;
use crate::module_facts::{ClassModel, ExportKind, ParsedFacts, TypeDecl, TypeShape};

/// Barrels/re-exports are followed at most this deep.
const MAX_DEPTH: usize = 3;
/// A factory's second argument whose imported property name is the type name.
const FACTORY_NAME_CONFIDENCE: f32 = 0.85;
/// A factory's second argument resolving to a model module literal.
const FACTORY_LITERAL_CONFIDENCE: f32 = 0.80;

/// The collection a generated CRUD leaf touches, and (when the type is an
/// object type with an explicit service) the class that declares the methods.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct P38Model {
  pub collection: String,
  pub confidence: f32,
  /// `(service file, class name)` — only for `new *ObjectType({ service })`.
  pub service: Option<(String, String)>,
}

/// Resolve the mixin's `type:` to a collection. `None` = no proof, no edge.
pub(crate) fn resolve_mixin_model(
  type_ref: Option<&TypeRef>,
  file: &str,
  facts: &ParsedFacts,
) -> Option<P38Model> {
  match type_ref? {
    TypeRef::Ident(symbol) => {
      let mut visited = HashSet::new();
      let (shape_file, shape) = find_type_shape(facts, file, symbol, &mut visited, 0)?;
      model_from_shape(facts, &shape_file, &shape)
    }
    // An inline factory call: `namespace_name` already required the guarded
    // T6′ name, so the factory is proven.
    TypeRef::Factory {
      callee,
      model_arg,
      type_name,
    } => model_from_factory(
      facts,
      file,
      callee,
      model_arg.as_deref(),
      type_name.as_deref(),
    ),
  }
}

fn model_from_shape(facts: &ParsedFacts, file: &str, shape: &TypeShape) -> Option<P38Model> {
  match shape {
    TypeShape::Object {
      service: Some(symbol),
      ..
    } => {
      let (class_file, class_name, class_model) =
        find_class_model(facts, file, symbol, &mut HashSet::new(), 0)?;
      Some(P38Model {
        collection: class_model.model.clone(),
        confidence: class_model.form.confidence(),
        service: Some((class_file, class_name)),
      })
    }
    // A type without `service` proves nothing about its data.
    TypeShape::Object { service: None, .. } => None,
    TypeShape::Factory {
      callee,
      model_arg,
      type_name,
      ..
    } => model_from_factory(facts, file, callee, model_arg.as_deref(), Some(type_name)),
  }
}

fn model_from_factory(
  facts: &ParsedFacts,
  file: &str,
  callee: &str,
  model_arg: Option<&str>,
  type_name: Option<&str>,
) -> Option<P38Model> {
  if callee.is_empty() {
    return None;
  }
  // Rule 4: the second argument's imported property name *is* the type name.
  if let (Some(arg), Some(name)) = (model_arg, type_name) {
    if let Some(binding) = facts.file(file).and_then(|found| found.imports.get(arg)) {
      if !binding.is_default && binding.name == name {
        return Some(P38Model {
          collection: name.to_owned(),
          confidence: FACTORY_NAME_CONFIDENCE,
          service: None,
        });
      }
    }
  }
  // Rule 5: the second argument resolves to a model module with a literal name.
  let literal = facts.resolve_model_literal(file, model_arg?)?;
  Some(P38Model {
    collection: literal,
    confidence: FACTORY_LITERAL_CONFIDENCE,
    service: None,
  })
}

/// The file + symbol that declares a GraphQL type shape, following imports,
/// re-exports and barrels. A default import falls back to the module's default
/// export (`module.exports = factory('Order', …)`).
fn find_type_shape(
  facts: &ParsedFacts,
  file: &str,
  symbol: &str,
  visited: &mut HashSet<(String, String)>,
  depth: usize,
) -> Option<(String, TypeShape)> {
  if depth > MAX_DEPTH || symbol.is_empty() || !visited.insert((file.to_owned(), symbol.to_owned()))
  {
    return None;
  }
  let found = facts.file(file)?;
  if let Some(shape) = found.type_shapes.get(symbol) {
    return Some((file.to_owned(), shape.clone()));
  }
  if let Some(TypeDecl::Alias(other)) = found.type_decls.get(symbol) {
    if let Some(hit) = find_type_shape(facts, file, other, visited, depth + 1) {
      return Some(hit);
    }
  }
  for reexport in &found.reexports {
    let Some(target) = facts.resolve_spec(file, &reexport.spec) else {
      continue;
    };
    let name = if reexport.imported == "*" {
      Some(symbol.to_owned())
    } else if reexport.local == symbol {
      Some(reexport.imported.clone())
    } else {
      None
    };
    if let Some(name) = name {
      if let Some(hit) = find_type_shape(facts, &target, &name, visited, depth + 1) {
        return Some(hit);
      }
    }
  }
  let binding = found.imports.get(symbol)?;
  let target = facts.resolve_spec(file, &binding.spec)?;
  if !binding.is_default {
    return find_type_shape(facts, &target, &binding.name, visited, depth + 1);
  }
  find_type_shape(facts, &target, symbol, visited, depth + 1)
    .or_else(|| default_type_shape(facts, &target, visited, depth + 1))
}

fn default_type_shape(
  facts: &ParsedFacts,
  file: &str,
  visited: &mut HashSet<(String, String)>,
  depth: usize,
) -> Option<(String, TypeShape)> {
  if depth > MAX_DEPTH || !visited.insert((file.to_owned(), String::new())) {
    return None;
  }
  let found = facts.file(file)?;
  if let Some(shape) = &found.default_shape {
    return Some((file.to_owned(), shape.clone()));
  }
  match &found.export {
    ExportKind::Alias(symbol) => find_type_shape(facts, file, symbol, visited, depth + 1),
    ExportKind::Barrel(spec) => {
      let target = facts.resolve_spec(file, spec)?;
      default_type_shape(facts, &target, visited, depth + 1)
    }
    _ => None,
  }
}

/// The file + class name of a service class with a proven model.
fn find_class_model(
  facts: &ParsedFacts,
  file: &str,
  symbol: &str,
  visited: &mut HashSet<(String, String)>,
  depth: usize,
) -> Option<(String, String, ClassModel)> {
  if depth > MAX_DEPTH || symbol.is_empty() || !visited.insert((file.to_owned(), symbol.to_owned()))
  {
    return None;
  }
  let found = facts.file(file)?;
  if let Some(model) = found.class_models.get(symbol) {
    return Some((file.to_owned(), symbol.to_owned(), model.clone()));
  }
  if let Some(TypeDecl::Alias(other)) = found.type_decls.get(symbol) {
    if let Some(hit) = find_class_model(facts, file, other, visited, depth + 1) {
      return Some(hit);
    }
  }
  for reexport in &found.reexports {
    let Some(target) = facts.resolve_spec(file, &reexport.spec) else {
      continue;
    };
    let name = if reexport.imported == "*" {
      Some(symbol.to_owned())
    } else if reexport.local == symbol {
      Some(reexport.imported.clone())
    } else {
      None
    };
    if let Some(name) = name {
      if let Some(hit) = find_class_model(facts, &target, &name, visited, depth + 1) {
        return Some(hit);
      }
    }
  }
  let binding = found.imports.get(symbol)?;
  let target = facts.resolve_spec(file, &binding.spec)?;
  if !binding.is_default {
    return find_class_model(facts, &target, &binding.name, visited, depth + 1);
  }
  find_class_model(facts, &target, symbol, visited, depth + 1).or_else(|| {
    // `module.exports = SomeService` / `module.exports = require('./x')`.
    let inner = facts.file(&target)?;
    match &inner.export {
      ExportKind::Alias(alias) => find_class_model(facts, &target, alias, visited, depth + 1),
      ExportKind::Barrel(spec) => {
        let nested = facts.resolve_spec(&target, spec)?;
        find_class_model(facts, &nested, symbol, visited, depth + 1)
      }
      _ => None,
    }
  })
}
