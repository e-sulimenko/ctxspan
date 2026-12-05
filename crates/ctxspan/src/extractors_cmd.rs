//! `ctxspan extractors list` and the shared extractor-resolution helper for `doctor`.
//!
//! Discovery is lenient: `--config`, then walk-up repo yaml, then home yaml.
//! A missing `.ctxspan/` is not an error here (D9).

use std::path::{Path, PathBuf};

use anyhow::Result;
use ctxspan_config::{
  find_repo_config_yaml, home_config_path, same_path, Config, ExtractorsConfig,
};
use serde::Serialize;

use crate::cli::ExtractorsCommand;
use crate::registry::{self, Overrides, Resolved};

const SCHEMA: &str = "ctxspan.extractors/1";

#[derive(Serialize)]
struct ConfigOut {
  files: Vec<String>,
  warnings: Vec<String>,
  errors: Vec<String>,
}

#[derive(Serialize)]
struct Totals {
  available: usize,
  enabled: usize,
  disabled: usize,
}

#[derive(Serialize)]
struct OptionOut {
  name: &'static str,
  kind: &'static str,
  doc: &'static str,
}

#[derive(Serialize)]
struct EntryOut {
  name: &'static str,
  phase: &'static str,
  since: &'static str,
  description: &'static str,
  enabled: bool,
  reason: String,
  source: String,
  needs: &'static [&'static str],
  order: usize,
  options: Vec<OptionOut>,
}

#[derive(Serialize)]
struct ListOutput {
  schema: &'static str,
  version: &'static str,
  config: ConfigOut,
  totals: Totals,
  extractors: Vec<EntryOut>,
}

pub fn run(cwd: &Path, explicit: &[PathBuf], cmd: &ExtractorsCommand) -> Result<()> {
  let ExtractorsCommand::List {
    json,
    all,
    extractors,
    no_extractor,
  } = cmd;
  let (layers, load_errors) = load_layers(cwd, explicit);
  let overrides = Overrides {
    extractors: extractors.clone(),
    no_extractor: no_extractor.clone(),
  };
  let (mut outcome, files) = resolve_layers(&layers, &overrides)?;
  outcome.errors.splice(0..0, load_errors);

  for error in &outcome.errors {
    eprintln!("error: {error}");
  }
  for warning in &outcome.resolved.warnings {
    eprintln!("warning: {warning}");
  }

  if *json {
    print_json(
      &outcome.resolved,
      &files,
      &outcome.errors,
      &outcome.resolved.warnings,
    )?;
  } else {
    print_text(&outcome.resolved, &files, *all);
  }
  Ok(())
}

/// Resolve from the current directory for `doctor` (no CLI overrides).
pub fn outcome_from_cwd(cwd: &Path) -> Result<registry::Outcome> {
  let (layers, load_errors) = load_layers(cwd, &[]);
  let (mut outcome, _) = resolve_layers(&layers, &Overrides::default())?;
  outcome.errors.splice(0..0, load_errors);
  Ok(outcome)
}

fn resolve_layers(
  layers: &[(PathBuf, ExtractorsConfig)],
  overrides: &Overrides,
) -> Result<(registry::Outcome, Vec<String>)> {
  let views: Vec<registry::Layer<'_>> = layers
    .iter()
    .map(|(path, config)| registry::Layer { path, config })
    .collect();
  let outcome = registry::resolve(&views, overrides)?;
  let files = layers
    .iter()
    .map(|(path, _)| path.display().to_string())
    .collect();
  Ok((outcome, files))
}

fn load_layers(
  cwd: &Path,
  explicit: &[PathBuf],
) -> (Vec<(PathBuf, ExtractorsConfig)>, Vec<String>) {
  let mut candidates: Vec<PathBuf> = Vec::new();
  if explicit.is_empty() {
    let home = home_config_path();
    if home.is_file() {
      candidates.push(home);
    }
    if let Some(repo) = find_repo_config_yaml(cwd) {
      if !candidates.iter().any(|path| same_path(path, &repo)) {
        candidates.push(repo);
      }
    }
  } else {
    candidates.extend(explicit.iter().cloned());
  }

  let mut layers = Vec::new();
  let mut errors = Vec::new();
  for path in candidates {
    match Config::load(&path) {
      Ok(config) => layers.push((path, config.extractors)),
      Err(err) => errors.push(format!("{err:#}")),
    }
  }
  (layers, errors)
}

fn print_json(
  resolved: &Resolved,
  files: &[String],
  errors: &[String],
  warnings: &[String],
) -> Result<()> {
  let enabled = resolved.entries.len();
  let available = registry::all().len();
  let output = ListOutput {
    schema: SCHEMA,
    version: env!("CARGO_PKG_VERSION"),
    config: ConfigOut {
      files: files.to_vec(),
      warnings: warnings.to_vec(),
      errors: errors.to_vec(),
    },
    totals: Totals {
      available,
      enabled,
      disabled: available.saturating_sub(enabled),
    },
    extractors: resolved
      .states
      .iter()
      .enumerate()
      .map(|(index, (name, state))| {
        let entry = registry::get(name).expect("registry state");
        EntryOut {
          name: entry.name,
          phase: entry.phase.as_str(),
          since: entry.since,
          description: entry.description,
          enabled: state.enabled,
          reason: state.reason.clone(),
          source: state.source.as_str().to_owned(),
          needs: entry.needs,
          order: index + 1,
          options: entry
            .options
            .iter()
            .map(|spec| OptionOut {
              name: spec.name,
              kind: spec.kind.as_str(),
              doc: spec.doc,
            })
            .collect(),
        }
      })
      .collect(),
  };
  println!("{}", serde_json::to_string_pretty(&output)?);
  Ok(())
}

fn print_text(resolved: &Resolved, files: &[String], all: bool) {
  let enabled = resolved.entries.len();
  let available = registry::all().len();
  println!("ctxspan extractors — {enabled} of {available} enabled");
  if files.is_empty() {
    println!("config: (none; every extractor enabled)");
  } else {
    println!("config: {}", files.join(", "));
  }
  println!();
  println!(
    "  {:<3}{:<20}{:<11}{:<7}{:<8}{:<18}DESCRIPTION",
    "#", "NAME", "PHASE", "SINCE", "ENABLED", "REQUIRES"
  );

  let mut disabled = Vec::new();
  for (index, (name, state)) in resolved.states.iter().enumerate() {
    let entry = registry::get(name).expect("registry state");
    if !state.enabled && !all {
      disabled.push(format!("{} ({})", entry.name, state.reason));
      continue;
    }
    let needs = if entry.needs.is_empty() {
      "-".to_owned()
    } else {
      entry.needs.join(",")
    };
    let suffix = if state.enabled {
      String::new()
    } else {
      format!("  ({})", state.reason)
    };
    println!(
      "  {:<3}{:<20}{:<11}{:<7}{:<8}{:<18}{}{}",
      index + 1,
      entry.name,
      entry.phase.as_str(),
      entry.since,
      if state.enabled { "yes" } else { "no" },
      needs,
      entry.description,
      suffix
    );
  }
  if !disabled.is_empty() {
    println!();
    println!("disabled: {}", disabled.join(", "));
    println!("run `ctxspan extractors list --all` for disabled rows");
  }
}
