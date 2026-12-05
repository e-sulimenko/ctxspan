//! Single registration point for built-in extractors.
//!
//! Array order in [`ENTRIES`] **is** run order. Adding an extractor is a new
//! crate plus one entry here; `cli.rs` must not import extractor crates.

use std::collections::HashSet;
use std::path::Path;

use ctxspan_config::{ExtractOptions, ExtractorsConfig};
use ctxspan_core::Extractor;

use ctxspan_extract_clickhouse::ClickHouseExtractor;
use ctxspan_extract_env::EnvVarsExtractor;
use ctxspan_extract_express::ExpressRoutesExtractor;
use ctxspan_extract_fastify::FastifyExtractor;
use ctxspan_extract_graphql::GraphqlExtractor;
use ctxspan_extract_kafka::KafkaExtractor;
use ctxspan_extract_mongo::MongoQueriesExtractor;
use ctxspan_extract_nestjs::NestJsRoutesExtractor;
use ctxspan_extract_nextjs::NextJsExtractor;
use ctxspan_extract_prisma::PrismaExtractor;
use ctxspan_extract_rabbitmq::RabbitMqExtractor;
use ctxspan_extract_react::ReactComponentsExtractor;
use ctxspan_extract_redux::ReduxExtractor;
use ctxspan_extract_rust::{AxumRoutesExtractor, RustExtractor};
use ctxspan_extract_sequelize::SequelizeExtractor;
use ctxspan_extract_sql::{PgQueriesExtractor, SqlMigrationsExtractor};
use ctxspan_extract_ts::{HttpClientExtractor, TypeScriptExtractor};
use ctxspan_extract_typeorm::TypeOrmExtractor;

pub type Factory = fn() -> &'static dyn Extractor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
  Language,
  Http,
  Api,
  Data,
  Messaging,
  Env,
  Ui,
}

impl Phase {
  pub fn as_str(self) -> &'static str {
    match self {
      Phase::Language => "language",
      Phase::Http => "http",
      Phase::Api => "api",
      Phase::Data => "data",
      Phase::Messaging => "messaging",
      Phase::Env => "env",
      Phase::Ui => "ui",
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
  Bool,
  Int,
  Float,
  Str,
}

impl OptionKind {
  pub fn as_str(self) -> &'static str {
    match self {
      OptionKind::Bool => "bool",
      OptionKind::Int => "int",
      OptionKind::Float => "float",
      OptionKind::Str => "str",
    }
  }

  fn description(self) -> &'static str {
    match self {
      OptionKind::Bool => "a boolean",
      OptionKind::Int => "an integer",
      OptionKind::Float => "a number",
      OptionKind::Str => "a string",
    }
  }

  fn matches(self, value: &ctxspan_config::OptionValue) -> bool {
    use ctxspan_config::OptionValue;
    matches!(
      (self, value),
      (OptionKind::Bool, OptionValue::Bool(_))
        | (OptionKind::Int, OptionValue::Int(_))
        | (
          OptionKind::Float,
          OptionValue::Float(_) | OptionValue::Int(_)
        )
        | (OptionKind::Str, OptionValue::Str(_))
    )
  }
}

#[derive(Debug)]
pub struct OptionSpec {
  pub name: &'static str,
  pub kind: OptionKind,
  pub doc: &'static str,
}

pub struct ExtractorEntry {
  /// Must equal `Extractor::name()`.
  pub name: &'static str,
  pub description: &'static str,
  /// Version that introduced the extractor.
  pub since: &'static str,
  pub phase: Phase,
  /// At least one of these must be enabled; otherwise `resolve` warns.
  pub needs: &'static [&'static str],
  pub options: &'static [OptionSpec],
  pub factory: Factory,
}

macro_rules! shim {
  ($static_name:ident, $ty:ty, $value:expr, $fn_name:ident) => {
    static $static_name: $ty = $value;
    fn $fn_name() -> &'static dyn Extractor {
      &$static_name
    }
  };
}

shim!(RUST_CORE, RustExtractor, RustExtractor, rust_core);
shim!(
  AXUM_ROUTES,
  AxumRoutesExtractor,
  AxumRoutesExtractor,
  axum_routes
);
shim!(
  SQL_MIGRATIONS,
  SqlMigrationsExtractor,
  SqlMigrationsExtractor,
  sql_migrations
);
shim!(
  TYPESCRIPT_CORE,
  TypeScriptExtractor,
  TypeScriptExtractor,
  typescript_core
);
shim!(
  PG_QUERIES,
  PgQueriesExtractor,
  PgQueriesExtractor,
  pg_queries
);
shim!(
  MONGODB_QUERIES,
  MongoQueriesExtractor,
  MongoQueriesExtractor,
  mongodb_queries
);
shim!(ENV_VARS, EnvVarsExtractor, EnvVarsExtractor, env_vars);
shim!(
  EXPRESS_ROUTES,
  ExpressRoutesExtractor,
  ExpressRoutesExtractor,
  express_routes
);
shim!(
  NESTJS_ROUTES,
  NestJsRoutesExtractor,
  NestJsRoutesExtractor,
  nestjs_routes
);
shim!(GRAPHQL, GraphqlExtractor, GraphqlExtractor, graphql);
shim!(
  REACT_COMPONENTS,
  ReactComponentsExtractor,
  ReactComponentsExtractor,
  react_components
);
shim!(
  HTTP_CLIENT,
  HttpClientExtractor,
  HttpClientExtractor,
  http_client
);
shim!(SEQUELIZE, SequelizeExtractor, SequelizeExtractor, sequelize);
shim!(KAFKAJS, KafkaExtractor, KafkaExtractor, kafkajs);
shim!(PRISMA, PrismaExtractor, PrismaExtractor, prisma);
shim!(TYPEORM, TypeOrmExtractor, TypeOrmExtractor, typeorm);
shim!(NEXTJS, NextJsExtractor, NextJsExtractor, nextjs);
shim!(RABBITMQ, RabbitMqExtractor, RabbitMqExtractor, rabbitmq);
shim!(
  CLICKHOUSE,
  ClickHouseExtractor,
  ClickHouseExtractor,
  clickhouse
);
shim!(FASTIFY, FastifyExtractor, FastifyExtractor, fastify);
shim!(REDUX, ReduxExtractor, ReduxExtractor, redux);

const PRISMA_OPTIONS: &[OptionSpec] = &[OptionSpec {
  name: "field_level",
  kind: OptionKind::Bool,
  doc: "emit field-level READS/WRITES for Prisma select/where/data (default true)",
}];

/// Run order. Do not reorder: extractors seed each other (`rust-core` before
/// `axum-routes`, `typescript-core` before every TS-dependent one, schema/data
/// before ORM call linking, HTTP/UI in the historical tail).
pub static ENTRIES: &[ExtractorEntry] = &[
  ExtractorEntry {
    name: "rust-core",
    description: "Rust files, modules, fns, structs, CALLS, IMPORTS",
    since: "v0.1",
    phase: Phase::Language,
    needs: &[],
    options: &[],
    factory: rust_core,
  },
  ExtractorEntry {
    name: "axum-routes",
    description: "Axum .route() -> route + HANDLES",
    since: "v0.2",
    phase: Phase::Http,
    needs: &["rust-core"],
    options: &[],
    factory: axum_routes,
  },
  ExtractorEntry {
    name: "sql-migrations",
    description: "SQL migrations -> table/column nodes",
    since: "v0.2",
    phase: Phase::Data,
    needs: &[],
    options: &[],
    factory: sql_migrations,
  },
  ExtractorEntry {
    name: "typescript-core",
    description: "TypeScript/JS files, symbols, CALLS, IMPORTS",
    since: "v0.2",
    phase: Phase::Language,
    needs: &[],
    options: &[],
    factory: typescript_core,
  },
  ExtractorEntry {
    name: "pg-queries",
    description: "pg client SQL -> table/column READS/WRITES",
    since: "v0.2",
    phase: Phase::Data,
    needs: &["rust-core", "typescript-core"],
    options: &[],
    factory: pg_queries,
  },
  ExtractorEntry {
    name: "mongodb-queries",
    description: "mongoose/Mongo calls -> collection READS/WRITES",
    since: "v0.2",
    phase: Phase::Data,
    needs: &["rust-core", "typescript-core"],
    options: &[],
    factory: mongodb_queries,
  },
  ExtractorEntry {
    name: "env-vars",
    description: "process.env / os.environ -> env nodes + READS",
    since: "v0.2",
    phase: Phase::Env,
    needs: &["rust-core", "typescript-core"],
    options: &[],
    factory: env_vars,
  },
  ExtractorEntry {
    name: "express-routes",
    description: "Express mounts -> route + HANDLES",
    since: "v0.3",
    phase: Phase::Http,
    needs: &["typescript-core"],
    options: &[],
    factory: express_routes,
  },
  ExtractorEntry {
    name: "nestjs-routes",
    description: "NestJS @Controller/@Get -> route + HANDLES",
    since: "v0.3",
    phase: Phase::Http,
    needs: &["typescript-core"],
    options: &[],
    factory: nestjs_routes,
  },
  ExtractorEntry {
    name: "graphql",
    description: "GraphQL schema/operations -> gql, RESOLVES",
    since: "v0.3",
    phase: Phase::Http,
    needs: &["typescript-core"],
    options: &[],
    factory: graphql,
  },
  ExtractorEntry {
    name: "react-components",
    description: "React components/hooks -> RENDERS, USES_HOOK",
    since: "v0.3",
    phase: Phase::Ui,
    needs: &["typescript-core"],
    options: &[],
    factory: react_components,
  },
  ExtractorEntry {
    name: "http-client",
    description: "fetch/axios calls -> api nodes + IMPORTS/CALLS",
    since: "v0.3",
    phase: Phase::Api,
    needs: &["typescript-core", "rust-core"],
    options: &[],
    factory: http_client,
  },
  ExtractorEntry {
    name: "sequelize",
    description: "Sequelize models/queries -> table + READS/WRITES",
    since: "v0.4",
    phase: Phase::Data,
    needs: &["typescript-core"],
    options: &[],
    factory: sequelize,
  },
  ExtractorEntry {
    name: "kafkajs",
    description: "Kafka producer/consumer -> topic + PUBLISHES/CONSUMES",
    since: "v0.4",
    phase: Phase::Messaging,
    needs: &["typescript-core"],
    options: &[],
    factory: kafkajs,
  },
  ExtractorEntry {
    name: "prisma",
    description: "Prisma schema + client calls -> table/column READS/WRITES",
    since: "v0.5",
    phase: Phase::Data,
    needs: &["typescript-core"],
    options: PRISMA_OPTIONS,
    factory: prisma,
  },
  ExtractorEntry {
    name: "typeorm",
    description: "TypeORM entities/repositories -> table/column READS/WRITES",
    since: "v0.5",
    phase: Phase::Data,
    needs: &["typescript-core"],
    options: &[],
    factory: typeorm,
  },
  ExtractorEntry {
    name: "nextjs",
    description: "Next.js API routes/pages -> route + HANDLES",
    since: "v0.5",
    phase: Phase::Http,
    needs: &["typescript-core"],
    options: &[],
    factory: nextjs,
  },
  ExtractorEntry {
    name: "rabbitmq",
    description: "amqplib exchanges/queues -> PUBLISHES/CONSUMES",
    since: "v0.5",
    phase: Phase::Messaging,
    needs: &["typescript-core"],
    options: &[],
    factory: rabbitmq,
  },
  ExtractorEntry {
    name: "clickhouse",
    description: "ClickHouse client calls -> ch_table/ch_column READS/WRITES",
    since: "v0.5",
    phase: Phase::Data,
    needs: &["rust-core", "typescript-core"],
    options: &[],
    factory: clickhouse,
  },
  ExtractorEntry {
    name: "fastify",
    description: "Fastify routes -> route + HANDLES",
    since: "v0.5",
    phase: Phase::Http,
    needs: &["typescript-core"],
    options: &[],
    factory: fastify,
  },
  ExtractorEntry {
    name: "redux",
    description: "Redux slices/store -> slice + READS",
    since: "v0.8",
    phase: Phase::Ui,
    needs: &["typescript-core"],
    options: &[],
    factory: redux,
  },
];

pub fn all() -> &'static [ExtractorEntry] {
  ENTRIES
}

pub fn get(name: &str) -> Option<&'static ExtractorEntry> {
  ENTRIES.iter().find(|entry| entry.name == name)
}

pub struct Layer<'a> {
  pub path: &'a Path,
  pub config: &'a ExtractorsConfig,
}

#[derive(Debug, Clone, Default)]
pub struct Overrides {
  /// `--extractors` allowlist; wins over config `disable`.
  pub extractors: Vec<String>,
  /// `--no-extractor`; repeatable.
  pub no_extractor: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
  Default,
  EnableList,
  Selected,
  ConfigDisable,
  CliDisable,
  NotInEnable,
}

impl Source {
  pub fn as_str(&self) -> &'static str {
    match self {
      Source::Default => "default",
      Source::EnableList => "enable_list",
      Source::Selected => "selected",
      Source::ConfigDisable => "config_disable",
      Source::CliDisable => "cli_disable",
      Source::NotInEnable => "not_in_enable",
    }
  }
}

pub struct EntryState {
  pub enabled: bool,
  pub reason: String,
  pub source: Source,
}

pub struct Resolved {
  pub entries: Vec<&'static ExtractorEntry>,
  pub options: ExtractOptions,
  /// Per entry, in `ENTRIES` order (for `extractors list` / `doctor`).
  pub states: Vec<(&'static str, EntryState)>,
  pub warnings: Vec<String>,
}

pub struct Outcome {
  pub resolved: Resolved,
  pub errors: Vec<String>,
}

/// Resolve enabled extractors. `Err` is reserved for future I/O; validation
/// problems are returned in [`Outcome::errors`] so `list` and `doctor` can show
/// them without losing the picture.
pub fn resolve(layers: &[Layer<'_>], overrides: &Overrides) -> anyhow::Result<Outcome> {
  let mut errors = Vec::new();

  for layer in layers {
    for name in layer.config.enable.iter().flatten() {
      if get(name).is_none() {
        errors.push(unknown_extractor(name, layer.path, "extractors.enable"));
      }
    }
    for name in &layer.config.disable {
      if get(name).is_none() {
        errors.push(unknown_extractor(name, layer.path, "extractors.disable"));
      }
    }
    for (name, keys) in &layer.config.options {
      let Some(entry) = get(name) else {
        errors.push(unknown_extractor(name, layer.path, "extractors.options"));
        continue;
      };
      for (key, value) in keys {
        let Some(spec) = entry.options.iter().find(|spec| spec.name == key) else {
          let known = if entry.options.is_empty() {
            "none".to_owned()
          } else {
            entry
              .options
              .iter()
              .map(|spec| spec.name)
              .collect::<Vec<_>>()
              .join(", ")
          };
          errors.push(format!(
            "unknown option `{key}` for extractor `{name}` in {} (extractors.options); known: {known}",
            layer.path.display()
          ));
          continue;
        };
        if let Some(value) = value {
          if !spec.kind.matches(value) {
            errors.push(format!(
              "extractors.options.{name}.{key} in {} must be {}",
              layer.path.display(),
              spec.kind.description()
            ));
          }
        }
      }
    }
  }

  let mut merged = ExtractorsConfig::default();
  for layer in layers {
    merged = merged.merge(layer.config);
  }
  if let Some(enable) = &mut merged.enable {
    let mut seen = Vec::new();
    enable.retain(|name| {
      if seen.contains(name) {
        false
      } else {
        seen.push(name.clone());
        true
      }
    });
  }

  let config_enable = merged.enable.clone();
  let cli_allow = !overrides.extractors.is_empty();

  if !cli_allow && !merged.disable.is_empty() {
    if let Some(enable) = &config_enable {
      for name in enable {
        if merged.disable.contains(name) {
          let path = layer_with_disable(layers, name)
            .or_else(|| layer_with_enable(layers, name))
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "ctxspan.yaml".to_owned());
          errors.push(format!("`{name}` is both enabled and disabled ({path})"));
        }
      }
    }
  }

  for name in &overrides.no_extractor {
    if get(name).is_none() {
      errors.push(unknown_cli(name, "--no-extractor"));
    }
  }
  for name in &overrides.extractors {
    if get(name).is_none() {
      errors.push(unknown_cli(name, "--extractors"));
    }
  }

  let mut selected_names: HashSet<&'static str> = match &config_enable {
    Some(names) => names
      .iter()
      .filter_map(|name| get(name).map(|entry| entry.name))
      .collect(),
    None => ENTRIES.iter().map(|entry| entry.name).collect(),
  };
  for name in &merged.disable {
    selected_names.remove(name.as_str());
  }
  for name in &overrides.no_extractor {
    selected_names.remove(name.as_str());
  }
  if cli_allow {
    // CLI allowlist wins over config `disable`; duplicates are a set, not a rerun.
    selected_names = overrides
      .extractors
      .iter()
      .filter_map(|name| get(name).map(|entry| entry.name))
      .collect();
  }
  // Frozen run order: the user controls the SET, `ENTRIES` controls the order.
  let selected: Vec<&'static ExtractorEntry> = ENTRIES
    .iter()
    .filter(|entry| selected_names.contains(entry.name))
    .collect();

  let enabled_names: Vec<&str> = selected.iter().map(|entry| entry.name).collect();
  let mut warnings = Vec::new();
  for entry in &selected {
    if entry.needs.is_empty() {
      continue;
    }
    if !entry.needs.iter().any(|need| enabled_names.contains(need)) {
      warnings.push(format!(
        "extractor `{}` runs without {}: dependent links may be missing",
        entry.name,
        entry.needs.join("/")
      ));
    }
  }
  for (name, keys) in &merged.options {
    if keys.values().any(Option::is_some) && !enabled_names.contains(&name.as_str()) {
      warnings.push(format!(
        "options for disabled extractor `{name}` are ignored (extractors.options)"
      ));
    }
  }

  let states = ENTRIES
    .iter()
    .map(|entry| {
      let state = entry_state(entry, &selected, layers, overrides, &merged, &config_enable);
      (entry.name, state)
    })
    .collect();

  Ok(Outcome {
    resolved: Resolved {
      entries: selected,
      options: ExtractOptions::from_config(&merged),
      states,
      warnings,
    },
    errors,
  })
}

fn entry_state(
  entry: &'static ExtractorEntry,
  selected: &[&'static ExtractorEntry],
  layers: &[Layer<'_>],
  overrides: &Overrides,
  merged: &ExtractorsConfig,
  config_enable: &Option<Vec<String>>,
) -> EntryState {
  let enabled = selected.iter().any(|item| item.name == entry.name);
  if enabled {
    let (source, reason) = if !overrides.extractors.is_empty() {
      (Source::Selected, "selected by --extractors".to_owned())
    } else if config_enable.is_some() {
      let path = layer_with_enable(layers, entry.name)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "ctxspan.yaml".to_owned());
      (Source::EnableList, format!("in extractors.enable ({path})"))
    } else {
      (Source::Default, "default".to_owned())
    };
    return EntryState {
      enabled,
      reason,
      source,
    };
  }

  if !overrides.extractors.is_empty() {
    return EntryState {
      enabled,
      reason: "not selected by --extractors".to_owned(),
      source: Source::NotInEnable,
    };
  }
  if overrides.no_extractor.iter().any(|name| name == entry.name) {
    return EntryState {
      enabled,
      reason: "disabled by --no-extractor".to_owned(),
      source: Source::CliDisable,
    };
  }
  if merged.disable.iter().any(|name| name == entry.name) {
    let path = layer_with_disable(layers, entry.name)
      .map(|path| path.display().to_string())
      .unwrap_or_else(|| "ctxspan.yaml".to_owned());
    return EntryState {
      enabled,
      reason: format!("disabled in {path}"),
      source: Source::ConfigDisable,
    };
  }
  if config_enable.is_some() {
    let path = layer_with_enable(layers, entry.name)
      .map(|path| path.display().to_string())
      .unwrap_or_else(|| "ctxspan.yaml".to_owned());
    return EntryState {
      enabled,
      reason: format!("not in extractors.enable ({path})"),
      source: Source::NotInEnable,
    };
  }
  EntryState {
    enabled,
    reason: "default".to_owned(),
    source: Source::Default,
  }
}

fn layer_with_disable<'a>(layers: &'a [Layer<'_>], name: &str) -> Option<&'a Path> {
  layers
    .iter()
    .rev()
    .find(|layer| layer.config.disable.iter().any(|item| item == name))
    .map(|layer| layer.path)
}

fn layer_with_enable<'a>(layers: &'a [Layer<'_>], name: &str) -> Option<&'a Path> {
  layers
    .iter()
    .rev()
    .find(|layer| {
      layer
        .config
        .enable
        .as_ref()
        .is_some_and(|names| names.iter().any(|item| item == name))
    })
    .map(|layer| layer.path)
}

pub fn extractors(resolved: &Resolved) -> Vec<&'static dyn Extractor> {
  resolved
    .entries
    .iter()
    .map(|entry| (entry.factory)())
    .collect()
}

fn unknown_extractor(name: &str, path: &Path, field: &str) -> String {
  format!(
    "unknown extractor `{name}` in {} ({field}){}",
    path.display(),
    hint_suffix(name)
  )
}

fn unknown_cli(name: &str, flag: &str) -> String {
  format!(
    "unknown extractor `{name}` in CLI {flag}{}",
    hint_suffix(name)
  )
}

fn hint_suffix(name: &str) -> String {
  let mut out = String::new();
  if let Some(first) = suggest(name).first() {
    out.push_str(&format!("; hint: did you mean `{first}`?"));
  }
  out.push_str(&format!(
    " Known: {}",
    ENTRIES
      .iter()
      .map(|entry| entry.name)
      .collect::<Vec<_>>()
      .join(", ")
  ));
  out
}

/// Closest registry names: substring, prefix, or a shared prefix of 3+ chars.
pub fn suggest(name: &str) -> Vec<&'static str> {
  let needle = name.to_ascii_lowercase();
  let mut out: Vec<&'static str> = Vec::new();
  for entry in ENTRIES {
    let hay = entry.name;
    let shared = hay
      .chars()
      .zip(needle.chars())
      .take_while(|(a, b)| a == b)
      .count();
    if hay.contains(&needle) || needle.contains(hay) || (needle.len() >= 3 && shared >= 3) {
      out.push(hay);
    }
  }
  out.truncate(3);
  out
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn cfg(json: &str) -> ExtractorsConfig {
    serde_json::from_str(json).unwrap()
  }

  fn layer<'a>(path: &'a Path, config: &'a ExtractorsConfig) -> Layer<'a> {
    Layer { path, config }
  }

  #[test]
  fn registry_order_is_frozen() {
    let names: Vec<&str> = all().iter().map(|entry| entry.name).collect();
    assert_eq!(
      names,
      vec![
        "rust-core",
        "axum-routes",
        "sql-migrations",
        "typescript-core",
        "pg-queries",
        "mongodb-queries",
        "env-vars",
        "express-routes",
        "nestjs-routes",
        "graphql",
        "react-components",
        "http-client",
        "sequelize",
        "kafkajs",
        "prisma",
        "typeorm",
        "nextjs",
        "rabbitmq",
        "clickhouse",
        "fastify",
        "redux",
      ]
    );
    assert_eq!(names.len(), 21);
  }

  #[test]
  fn entry_names_match_trait_names() {
    for entry in all() {
      assert_eq!((entry.factory)().name(), entry.name, "{}", entry.name);
    }
  }

  #[test]
  fn needs_reference_known_entries() {
    for entry in all() {
      for need in entry.needs {
        assert!(get(need).is_some(), "{} needs unknown {need}", entry.name);
      }
      let mut seen: Vec<&str> = Vec::new();
      for spec in entry.options {
        assert!(!seen.contains(&spec.name), "duplicate option {spec:?}");
        seen.push(spec.name);
      }
    }
  }

  #[test]
  fn default_resolve_enables_all_in_order() {
    let config = ExtractorsConfig::default();
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    let names: Vec<&str> = outcome
      .resolved
      .entries
      .iter()
      .map(|entry| entry.name)
      .collect();
    let expected: Vec<&str> = all().iter().map(|entry| entry.name).collect();
    assert_eq!(names, expected);
    assert_eq!(outcome.resolved.options, ExtractOptions::default());
    assert!(outcome.resolved.warnings.is_empty());
  }

  #[test]
  fn disable_removes_only_named() {
    let config = cfg("{\"disable\":[\"redux\"]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert_eq!(outcome.resolved.entries.len(), 20);
    assert!(!outcome
      .resolved
      .entries
      .iter()
      .any(|entry| entry.name == "redux"));
    let state = outcome
      .resolved
      .states
      .iter()
      .find(|(name, _)| *name == "redux")
      .unwrap();
    assert!(!state.1.enabled);
    assert_eq!(state.1.source, Source::ConfigDisable);
    assert!(state.1.reason.contains("disabled in"));
  }

  #[test]
  fn unknown_name_error_has_suggestion() {
    let config = cfg("{\"disable\":[\"redx\"]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert_eq!(outcome.errors.len(), 1);
    assert!(
      outcome.errors[0].contains("did you mean `redux`"),
      "{}",
      outcome.errors[0]
    );
    assert!(outcome.errors[0].contains(&path.display().to_string()));
  }

  #[test]
  fn enable_and_disable_conflict_is_error() {
    let config = cfg("{\"enable\":[\"redux\"],\"disable\":[\"redux\"]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert!(outcome
      .errors
      .iter()
      .any(|error| error.contains("both enabled and disabled")));
  }

  #[test]
  fn unknown_option_and_wrong_type() {
    let config = cfg("{\"options\":{\"prisma\":{\"field_levl\":true,\"field_level\":\"yes\"}}}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert!(outcome
      .errors
      .iter()
      .any(|error| error.contains("unknown option `field_levl`")));
    assert!(outcome
      .errors
      .iter()
      .any(|error| error.contains("must be a boolean")));
  }

  #[test]
  fn prerequisite_disabled_is_warning() {
    let config = cfg("{\"disable\":[\"typescript-core\"]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome
      .resolved
      .warnings
      .iter()
      .any(|warning| warning.contains("express-routes") && warning.contains("typescript-core")));
  }

  #[test]
  fn cli_allowlist_beats_config_disable() {
    let config = cfg("{\"disable\":[\"redux\"]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let overrides = Overrides {
      extractors: vec!["redux".to_owned()],
      ..Overrides::default()
    };
    let outcome = resolve(&[layer(&path, &config)], &overrides).unwrap();
    assert_eq!(outcome.resolved.entries.len(), 1);
    assert_eq!(outcome.resolved.entries[0].name, "redux");
    assert!(outcome.errors.is_empty());
  }

  #[test]
  fn cli_unknown_name_is_error() {
    let config = ExtractorsConfig::default();
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let overrides = Overrides {
      extractors: vec!["redx".to_owned()],
      ..Overrides::default()
    };
    let outcome = resolve(&[layer(&path, &config)], &overrides).unwrap();
    assert!(outcome.errors.iter().any(|error| error.contains("CLI")));
  }

  #[test]
  fn empty_enable_list_runs_nothing() {
    let config = cfg("{\"enable\":[]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert!(outcome.errors.is_empty());
    assert!(outcome.resolved.entries.is_empty());
  }

  #[test]
  fn user_order_does_not_change_run_order() {
    let first = cfg("{\"enable\":[\"typescript-core\",\"redux\"]}");
    let second = cfg("{\"enable\":[\"redux\",\"typescript-core\"]}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let names = |config: &ExtractorsConfig| -> Vec<&'static str> {
      resolve(&[layer(&path, config)], &Overrides::default())
        .unwrap()
        .resolved
        .entries
        .iter()
        .map(|entry| entry.name)
        .collect()
    };
    let expected = vec!["typescript-core", "redux"];
    assert_eq!(names(&first), expected);
    assert_eq!(names(&second), expected);

    let cli_names = |list: &[&str]| -> Vec<&'static str> {
      let overrides = Overrides {
        extractors: list.iter().map(|name| (*name).to_owned()).collect(),
        no_extractor: Vec::new(),
      };
      resolve(&[layer(&path, &first)], &overrides)
        .unwrap()
        .resolved
        .entries
        .iter()
        .map(|entry| entry.name)
        .collect()
    };
    assert_eq!(cli_names(&["redux", "typescript-core"]), expected);
    assert_eq!(cli_names(&["typescript-core", "redux"]), expected);
  }

  #[test]
  fn duplicate_cli_names_dedupe() {
    let config = ExtractorsConfig::default();
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let overrides = Overrides {
      extractors: vec!["rust-core".to_owned(), "rust-core".to_owned()],
      ..Overrides::default()
    };
    let outcome = resolve(&[layer(&path, &config)], &overrides).unwrap();
    assert_eq!(outcome.resolved.entries.len(), 1);
    assert_eq!(
      outcome
        .resolved
        .states
        .iter()
        .filter(|(_, state)| state.enabled)
        .count(),
      1
    );
  }

  #[test]
  fn unset_options_do_not_warn_for_disabled_extractor() {
    let config = cfg("{\"disable\":[\"prisma\"],\"options\":{\"prisma\":{\"field_level\":null}}}");
    let path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let outcome = resolve(&[layer(&path, &config)], &Overrides::default()).unwrap();
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(
      !outcome
        .resolved
        .warnings
        .iter()
        .any(|warning| warning.contains("options for disabled")),
      "{:?}",
      outcome.resolved.warnings
    );

    let empty = cfg("{\"options\":{},\"disable\":[\"prisma\"]}");
    let outcome = resolve(&[layer(&path, &empty)], &Overrides::default()).unwrap();
    assert!(!outcome
      .resolved
      .warnings
      .iter()
      .any(|warning| warning.contains("options for disabled")));
  }

  #[test]
  fn cli_module_has_no_extractor_imports() {
    assert!(!include_str!("cli.rs").contains("ctxspan_extract_"));
  }

  #[test]
  fn home_and_repo_layers_merge_only_extractors() {
    let home_path = PathBuf::from("/home/.ctxspan/ctxspan.yaml");
    let repo_path = PathBuf::from("/repo/.ctxspan/ctxspan.yaml");
    let home = cfg("{\"disable\":[\"kafkajs\"],\"options\":{\"prisma\":{\"field_level\":false}}}");
    let repo = cfg("{\"disable\":[\"redux\"]}");
    let outcome = resolve(
      &[layer(&home_path, &home), layer(&repo_path, &repo)],
      &Overrides::default(),
    )
    .unwrap();
    assert_eq!(outcome.resolved.entries.len(), 19);
    assert!(!outcome.resolved.options.bool("prisma", "field_level", true));
    let redux = outcome
      .resolved
      .states
      .iter()
      .find(|(name, _)| *name == "redux")
      .unwrap();
    assert!(redux.1.reason.contains(&repo_path.display().to_string()));
  }
}
