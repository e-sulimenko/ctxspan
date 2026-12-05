//! `ctxspan impact`: change set (files, git) → possibly affected nodes.
//!
//! Change providers use `std::process::Command` and `git` itself — no new crate.
//! Paths are read with `-z` (NUL-separated) so non-ASCII and quoted names survive.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use ctxspan_core::multi::IndexMark;
use ctxspan_core::query::NodeRef;
use ctxspan_core::{
  ImpactChecklistItem, ImpactQuery, ImpactResponse, ImpactSeverity, ImpactTarget, MultiGraph,
  WorkspaceQuery, IMPACT_ADVISORY, LOW_CONFIDENCE_THRESHOLD,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ImpactFormat {
  /// Human-readable report for a terminal
  Text,
  /// Stable JSON contract (`ctxspan.impact.v1`)
  Json,
  /// Pull-request comment
  Markdown,
}

/// `--fail-on` gate: an exit-3 CI check over the returned page.
///
/// Levels match `severity >= level`; families and kinds match `target.node.kind`.
/// Gates are OR-ed and repeatable/comma-separated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FailOnGate {
  /// Any `critical` target
  Critical,
  /// Any `high` or `critical` target
  High,
  /// Any `medium`, `high` or `critical` target
  Medium,
  /// Any target (severity is always at least `low`)
  Low,
  /// `route` or `gql`
  Api,
  /// `table`, `column`, `collection`, `ch_*`, `mongo_field`
  Data,
  /// `env`, `topic`, `queue`, `exchange`, `binding`
  Infra,
  Route,
  Gql,
  Table,
  Column,
  Collection,
  #[value(name = "ch_table")]
  ChTable,
  #[value(name = "ch_column")]
  ChColumn,
  Env,
  Topic,
  Queue,
  Exchange,
  Component,
  Hook,
}

impl FailOnGate {
  pub fn as_str(self) -> &'static str {
    match self {
      FailOnGate::Critical => "critical",
      FailOnGate::High => "high",
      FailOnGate::Medium => "medium",
      FailOnGate::Low => "low",
      FailOnGate::Api => "api",
      FailOnGate::Data => "data",
      FailOnGate::Infra => "infra",
      FailOnGate::Route => "route",
      FailOnGate::Gql => "gql",
      FailOnGate::Table => "table",
      FailOnGate::Column => "column",
      FailOnGate::Collection => "collection",
      FailOnGate::ChTable => "ch_table",
      FailOnGate::ChColumn => "ch_column",
      FailOnGate::Env => "env",
      FailOnGate::Topic => "topic",
      FailOnGate::Queue => "queue",
      FailOnGate::Exchange => "exchange",
      FailOnGate::Component => "component",
      FailOnGate::Hook => "hook",
    }
  }

  fn severity_gate(self) -> Option<ImpactSeverity> {
    match self {
      FailOnGate::Critical => Some(ImpactSeverity::Critical),
      FailOnGate::High => Some(ImpactSeverity::High),
      FailOnGate::Medium => Some(ImpactSeverity::Medium),
      FailOnGate::Low => Some(ImpactSeverity::Low),
      _ => None,
    }
  }

  fn matches_kind(self, kind: &str) -> bool {
    match self {
      FailOnGate::Api => matches!(kind, "route" | "gql"),
      FailOnGate::Data => matches!(
        kind,
        "table" | "column" | "collection" | "ch_table" | "ch_column" | "ch_mv" | "mongo_field"
      ),
      FailOnGate::Infra => matches!(kind, "env" | "topic" | "queue" | "exchange" | "binding"),
      _ => kind == self.as_str(),
    }
  }

  fn matches(self, target: &ImpactTarget) -> bool {
    match self.severity_gate() {
      Some(level) => target.severity >= level,
      None => self.matches_kind(&target.node.kind),
    }
  }
}

/// Outcome of checking `--fail-on` gates against the returned page.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct GateVerdict {
  pub matched_count: usize,
  /// First few matched ids, for the stderr reason (never the whole page).
  pub sample: Vec<String>,
  pub worst_severity: Option<ImpactSeverity>,
}

/// A target matches when any gate matches (gates are OR-ed).
pub(crate) fn gate_verdict(affected: &[ImpactTarget], gates: &[FailOnGate]) -> GateVerdict {
  let mut verdict = GateVerdict::default();
  for target in affected {
    if !gates.iter().any(|gate| gate.matches(target)) {
      continue;
    }
    verdict.matched_count += 1;
    if verdict.sample.len() < 5 {
      verdict.sample.push(target.node.id.clone());
    }
    verdict.worst_severity = Some(match verdict.worst_severity {
      Some(current) => current.max(target.severity),
      None => target.severity,
    });
  }
  verdict
}

/// Flags that produced the change set.
pub struct ChangeArgs<'a> {
  pub files: &'a [String],
  pub since: Option<&'a str>,
  pub staged: bool,
  pub working_tree: bool,
  pub stdin: bool,
}

/// `(files, sources)` — deduped paths in provider order, plus which providers ran.
pub fn collect_change_set(args: &ChangeArgs<'_>, cwd: &Path) -> Result<(Vec<String>, Vec<String>)> {
  let mut files: Vec<String> = Vec::new();
  let mut sources: Vec<String> = Vec::new();

  if !args.files.is_empty() {
    sources.push("files".to_owned());
    files.extend(args.files.iter().cloned());
  }

  let needs_git = args.since.is_some() || args.staged || args.working_tree;
  let git_root = if needs_git {
    Some(git_root(cwd)?)
  } else {
    None
  };

  if let Some(reference) = args.since {
    sources.push("since".to_owned());
    let root = git_root.as_ref().expect("git root when --since");
    let spec = since_spec(reference);
    files.extend(git_paths(
      root,
      &["diff", "--name-only", "-z", "--diff-filter=ACMRD", &spec],
    )?);
  }
  if args.staged {
    sources.push("staged".to_owned());
    let root = git_root.as_ref().expect("git root when --staged");
    files.extend(git_paths(
      root,
      &[
        "diff",
        "--cached",
        "--name-only",
        "-z",
        "--diff-filter=ACMRD",
      ],
    )?);
  }
  if args.working_tree {
    sources.push("working_tree".to_owned());
    let root = git_root.as_ref().expect("git root when --working-tree");
    // Everything not in a commit: staged + unstaged + untracked.
    files.extend(git_paths(
      root,
      &["diff", "HEAD", "--name-only", "-z", "--diff-filter=ACMRD"],
    )?);
    files.extend(git_paths(
      root,
      &["ls-files", "--others", "--exclude-standard", "-z"],
    )?);
  }
  if args.stdin {
    sources.push("stdin".to_owned());
    let mut text = String::new();
    std::io::stdin()
      .read_to_string(&mut text)
      .context("read changed paths from stdin")?;
    files.extend(parse_lines(&text));
  }

  if sources.is_empty() {
    bail!("no change source: pass --files, --since, --staged, --working-tree, or --stdin");
  }

  let files: Vec<String> = files
    .into_iter()
    .map(|path| path.trim().to_owned())
    .filter(|path| !path.is_empty())
    .collect();
  let mut seen: HashSet<String> = HashSet::new();
  let files = files
    .into_iter()
    .filter(|path| seen.insert(path.clone()))
    .collect();

  Ok((files, sources))
}

/// `REF` → `REF...HEAD` unless the caller already wrote an explicit range.
fn since_spec(reference: &str) -> String {
  if reference.contains("..") {
    reference.trim().to_owned()
  } else {
    format!("{}...HEAD", reference.trim())
  }
}

/// One path per line. Blank lines and `#` comments are skipped.
fn parse_lines(text: &str) -> Vec<String> {
  text
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty() && !line.starts_with('#'))
    .map(str::to_owned)
    .collect()
}

/// NUL-separated `git -z` output.
fn split_nul(bytes: &[u8]) -> Vec<String> {
  String::from_utf8_lossy(bytes)
    .split('\0')
    .filter(|item| !item.is_empty())
    .map(str::to_owned)
    .collect()
}

fn git_root(cwd: &Path) -> Result<PathBuf> {
  let output = match Command::new("git")
    .arg("-C")
    .arg(cwd)
    .args(["rev-parse", "--show-toplevel"])
    .output()
  {
    Ok(output) => output,
    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
      bail!("git not found; pass --files with the changed paths")
    }
    Err(err) => {
      return Err(err).with_context(|| format!("run git in {}", cwd.display()));
    }
  };
  if !output.status.success() {
    bail!(
      "{} is not a git repository; pass --files with the changed paths",
      cwd.display()
    );
  }
  let text = String::from_utf8_lossy(&output.stdout);
  let text = text.trim();
  if text.is_empty() {
    bail!(
      "{} is not a git repository; pass --files with the changed paths",
      cwd.display()
    );
  }
  Ok(PathBuf::from(text))
}

fn git_paths(root: &Path, args: &[&str]) -> Result<Vec<String>> {
  let sub = args.first().copied().unwrap_or("git");
  let output = Command::new("git")
    .arg("-C")
    .arg(root)
    .args(args)
    .output()
    .with_context(|| format!("run git {sub}"))?;
  if !output.status.success() {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if stderr.contains("unknown revision")
      || stderr.contains("bad revision")
      || stderr.contains("ambiguous argument")
    {
      bail!("git {sub} failed: {stderr}. The ref may not be fetched; try git fetch origin.");
    }
    bail!("git {sub} failed: {stderr}");
  }
  Ok(split_nul(&output.stdout))
}

/// Collect the change set, run impact, print in `format`.
///
/// Returns the process exit code: `0` normally, `3` when `fail_on` matched at
/// least one target on the returned page. The report is printed first; stderr
/// carries the reason (and a partial-report warning) so stdout stays clean.
#[allow(clippy::too_many_arguments)]
pub fn run_impact(
  graphs: &mut MultiGraph,
  cwd: &Path,
  change: &ChangeArgs<'_>,
  depth: usize,
  limit: usize,
  include_tests: bool,
  format: ImpactFormat,
  fail_on: &[FailOnGate],
  workspace: Option<&WorkspaceQuery>,
) -> Result<u8> {
  let (files, sources) = collect_change_set(change, cwd)?;
  let query = ImpactQuery {
    files,
    depth,
    limit,
    include_tests,
    base_dir: Some(cwd.display().to_string()),
    sources,
  };
  let mark = graphs.freshness(None)?;
  let response = match workspace {
    Some(options) => graphs.impact_workspace(&query, None, options)?,
    None => graphs.impact(&query, None)?,
  };
  match format {
    ImpactFormat::Json => println!("{}", graphs.answer_json(None, &response)?),
    ImpactFormat::Text => print!("{}", render_text(&response, &mark)),
    ImpactFormat::Markdown => print!("{}", render_markdown(&response, &mark)),
  }
  if fail_on.is_empty() {
    return Ok(0);
  }

  // The caller exits with `process::exit`, which does not flush stdout.
  {
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
  }
  let summary = &response.summary;
  if summary.partial {
    eprintln!(
      "ctxspan: warning: impact report is partial (omitted_by_limit={}, unmatched_files={}, excluded_test_files={}); --fail-on checks the returned page only.",
      summary.omitted_by_limit,
      response.unmatched_files.len(),
      response.excluded_test_files.len(),
    );
  }

  let verdict = gate_verdict(&response.affected, fail_on);
  if verdict.matched_count == 0 {
    return Ok(0);
  }
  let gates: Vec<&str> = fail_on.iter().map(|gate| gate.as_str()).collect();
  eprintln!(
    "ctxspan: --fail-on {} matched {} affected node(s): {}. Exit code 3.",
    gates.join(","),
    verdict.matched_count,
    verdict.sample.join(", "),
  );
  Ok(3)
}

fn human_age(seconds: u64) -> String {
  if seconds < 90 {
    format!("{seconds}s")
  } else if seconds < 90 * 60 {
    format!("{}m", seconds / 60)
  } else {
    format!("{}h", seconds / 3600)
  }
}

fn index_age(mark: &IndexMark) -> String {
  match mark.index_age_seconds {
    Some(age) => human_age(age),
    None => "unknown age".to_owned(),
  }
}

fn tests_label(include_tests: bool) -> &'static str {
  if include_tests {
    "tests included"
  } else {
    "tests excluded"
  }
}

fn files_label(count: usize) -> &'static str {
  if count == 1 {
    "file"
  } else {
    "files"
  }
}

fn where_of_target(node: &NodeRef) -> Option<String> {
  match (&node.path, node.line) {
    (Some(path), Some(line)) => Some(format!("{path}:{line}")),
    (Some(path), None) => Some(path.clone()),
    _ => None,
  }
}

fn confidence_cell(confidence: Option<f32>) -> String {
  confidence
    .map(|value| format!("{value:.2}"))
    .unwrap_or_default()
}

fn format_row(cells: &[String], widths: &[usize]) -> String {
  let mut text = String::from(" ");
  for (index, cell) in cells.iter().enumerate() {
    text.push_str(&format!("{:<width$}", cell, width = widths[index]));
    text.push_str(if index + 1 == cells.len() { "" } else { "  " });
  }
  text.trim_end().to_owned()
}

fn widths_for(rows: &[[String; 6]], headers: &[&str; 6]) -> [usize; 6] {
  let mut widths: [usize; 6] = std::array::from_fn(|index| headers[index].len());
  for row in rows {
    for (index, cell) in row.iter().enumerate() {
      widths[index] = widths[index].max(cell.len());
    }
  }
  widths
}

fn confidence_summary(summary: &ctxspan_core::ImpactSummary) -> Option<String> {
  if summary.confidence_samples == 0 {
    return None;
  }
  let min = summary
    .min_confidence
    .map(|value| format!("{value:.2}"))
    .unwrap_or_else(|| "?".to_owned());
  let median = summary
    .median_confidence
    .map(|value| format!("{value:.2}"))
    .unwrap_or_else(|| "?".to_owned());
  Some(format!(
    "confidence: min {min} · median {median} · {} low (<{LOW_CONFIDENCE_THRESHOLD})",
    summary.low_confidence_edges
  ))
}

fn tests_line(response: &ImpactResponse) -> Option<String> {
  let changed = response.excluded_test_files.len();
  let targets = response.summary.test_targets_excluded;
  if changed == 0 && targets == 0 {
    return None;
  }
  Some(format!(
    "tests: {changed} changed test file(s) skipped, {targets} test target(s) hidden (--include-tests to see them)"
  ))
}

const SEVERITY_LEGEND: &str = "severity: critical = API/data/infra ≤2 hops (≤1 for write effects); high = 3 hops or UI; medium = callers/UI on 2–3 hops, read effects on 2; low = structural, import-only, tests.";

pub fn render_text(response: &ImpactResponse, mark: &IndexMark) -> String {
  let mut out = String::new();
  if mark.stale {
    out.push_str(&format!(
      "WARNING index is {} old — run ctxspan index\n",
      index_age(mark)
    ));
  }
  let summary = &response.summary;
  let worst = summary
    .worst_severity
    .map(|severity| format!(", worst {severity}"))
    .unwrap_or_default();
  out.push_str(&format!(
    "IMPACT  {} {} → {} affected (depth {}, limit {}, {}{}, index {} old)\n",
    summary.files,
    files_label(summary.files),
    summary.affected_nodes,
    response.query.depth,
    response.query.limit,
    tests_label(response.query.include_tests),
    worst,
    index_age(mark),
  ));

  if !response.changed.is_empty() {
    out.push_str(&format!("changed ({})\n", response.changed.len()));
    let width = response
      .changed
      .iter()
      .map(|node| node.id.len())
      .max()
      .unwrap_or(0);
    for node in &response.changed {
      let location = where_of_target(node).unwrap_or_default();
      out.push_str(&format!("  {:<width$}  {}\n", node.id, location));
    }
    out.push('\n');
  }

  out.push_str(&format!(
    "what to check first ({})\n",
    response.checklist.len()
  ));
  if !response.checklist.is_empty() {
    let rows: Vec<[String; 6]> = response.checklist.iter().map(checklist_row).collect();
    for (label, severity) in severity_groups() {
      let group: Vec<[String; 6]> = response
        .checklist
        .iter()
        .filter(|item| item.severity == severity)
        .map(checklist_row)
        .collect();
      if group.is_empty() {
        continue;
      }
      out.push_str(&format!("  {label}\n"));
      for row in &group {
        out.push_str("  ");
        out.push_str(&format_row(
          row,
          &widths_for(&rows, &["#", "NODE", "WHERE", "DIST", "VIA", "CONF"]),
        ));
        out.push('\n');
      }
    }

    let also = &response.affected[response.checklist.len().min(response.affected.len())..];
    if !also.is_empty() {
      let also_rows: Vec<[String; 6]> = also
        .iter()
        .enumerate()
        .map(|(index, target)| {
          [
            (response.checklist.len() + index + 1).to_string(),
            target.node.id.clone(),
            where_of_target(&target.node).unwrap_or_default(),
            String::new(),
            target.severity.to_string(),
            target.relation.clone().unwrap_or_default(),
          ]
        })
        .collect();
      out.push_str(&format!("  also affected ({})\n", also.len()));
      let headers = ["#", "NODE", "WHERE", "SEV", "VIA", "CONF"];
      let widths = widths_for(&also_rows, &headers);
      for row in &also_rows {
        out.push_str("  ");
        out.push_str(&format_row(row, &widths));
        out.push('\n');
      }
    }
    if summary.omitted_by_limit > 0 {
      out.push_str(&format!(
        " … and {} more (raise --limit)\n",
        summary.omitted_by_limit
      ));
    }
  }
  out.push('\n');

  if let Some(line) = confidence_summary(summary) {
    out.push_str(&line);
    out.push('\n');
  }
  if let Some(line) = tests_line(response) {
    out.push_str(&line);
    out.push('\n');
  }
  if !response.changed.is_empty() || !response.affected.is_empty() {
    out.push('\n');
  }

  if !response.unmatched_files.is_empty() {
    out.push_str(&format!(
      "not matched ({})\n",
      response.unmatched_files.len()
    ));
    for input in &response.unmatched_files {
      let matched_by = response
        .files
        .iter()
        .find(|file| &file.input == input)
        .map(|file| file.matched_by.as_str())
        .unwrap_or("none");
      let note = if matched_by == "directory" {
        "directories are not expanded; pass the changed files"
      } else if matched_by == "ambiguous" {
        "matches more than one path; pass the full path"
      } else {
        "no nodes in the graph (not indexed, or deleted?)"
      };
      out.push_str(&format!("  {input} — {note}\n"));
    }
    out.push('\n');
  }

  if !response.unlinked.is_empty() {
    out.push_str(&format!(
      "{} incomplete path{}\n",
      response.unlinked.len(),
      if response.unlinked.len() == 1 {
        ""
      } else {
        "s"
      }
    ));
    for item in &response.unlinked {
      out.push_str(&format!("  {} — {}\n", item.id, item.reason));
    }
    out.push('\n');
  }

  out.push_str(SEVERITY_LEGEND);
  out.push('\n');
  out.push_str(&format!("advisory: {}\n", response.advisory));
  if let Some(next) = &response.next_step {
    out.push_str(&format!("next: {next}\n"));
  }
  out
}

fn checklist_row(item: &ImpactChecklistItem) -> [String; 6] {
  [
    item.rank.to_string(),
    item.node.id.clone(),
    where_of_target(&item.node).unwrap_or_default(),
    format!("d{}", item.distance),
    item.relation.clone().unwrap_or_default(),
    confidence_cell(item.confidence),
  ]
}

fn severity_groups() -> [(&'static str, ImpactSeverity); 4] {
  [
    ("CRITICAL", ImpactSeverity::Critical),
    ("HIGH", ImpactSeverity::High),
    ("MEDIUM", ImpactSeverity::Medium),
    ("LOW", ImpactSeverity::Low),
  ]
}

fn md_escape(text: &str) -> String {
  text.replace('|', "\\|")
}

pub fn render_markdown(response: &ImpactResponse, mark: &IndexMark) -> String {
  let summary = &response.summary;
  let mut out = String::new();
  out.push_str(&format!(
    "## ctxspan impact — {} possibly affected\n\n",
    summary.affected_nodes
  ));
  out.push_str(&format!(
    "`{} {} · depth {} · limit {} · {} · index {} old`\n\n",
    summary.files,
    files_label(summary.files),
    response.query.depth,
    response.query.limit,
    tests_label(response.query.include_tests),
    index_age(mark),
  ));
  if mark.stale {
    out.push_str(&format!(
      "> WARNING: index is {} old — run `ctxspan index`.\n\n",
      index_age(mark)
    ));
  }

  if let Some(worst) = summary.worst_severity {
    out.push_str(&format!("**Worst: {worst}**"));
    if summary.confidence_samples > 0 {
      out.push_str(&format!(
        " · confidence min {:.2} · median {:.2} · low-confidence {}/{} (<{})",
        summary.min_confidence.unwrap_or_default(),
        summary.median_confidence.unwrap_or_default(),
        summary.low_confidence_edges,
        summary.confidence_samples,
        LOW_CONFIDENCE_THRESHOLD,
      ));
    }
    out.push_str("\n\n");
  }
  if let Some(line) = tests_line(response) {
    out.push_str(&format!("{line}\n\n"));
  }

  if !response.affected.is_empty() {
    out.push_str("| Kind | Count |\n|---|---|\n");
    let rows = [
      ("routes", summary.routes),
      ("gql", summary.gql),
      ("tables", summary.tables),
      ("columns", summary.columns),
      ("collections", summary.collections),
      ("ch tables", summary.ch_tables),
      ("ch columns", summary.ch_columns),
      ("env", summary.env),
      ("topics", summary.topics),
      ("queues", summary.queues),
      ("exchanges", summary.exchanges),
      ("components", summary.components),
      ("hooks", summary.hooks),
      ("functions", summary.functions),
      ("other", summary.other),
    ];
    for (label, count) in rows {
      if count > 0 {
        out.push_str(&format!("| {label} | {count} |\n"));
      }
    }
    out.push('\n');

    out.push_str(&format!(
      "### What to check first ({})\n\n",
      response.checklist.len()
    ));
    out.push_str("| # | Severity | Node | Kind | Dist | Where | Via | Conf |\n");
    out.push_str("|---|----------|------|------|------|-------|-----|------|\n");
    for item in &response.checklist {
      out.push_str(&format!(
        "| {} | {} | `{}` | {} | {} | `{}` | {} | {} |\n",
        item.rank,
        item.severity,
        md_escape(&item.node.id),
        item.node.kind,
        item.distance,
        md_escape(&where_of_target(&item.node).unwrap_or_default()),
        item.relation.clone().unwrap_or_default(),
        confidence_cell(item.confidence),
      ));
    }
    out.push('\n');

    let also = &response.affected[response.checklist.len().min(response.affected.len())..];
    if !also.is_empty() {
      out.push_str(&format!(
        "<details><summary>Also affected ({})</summary>\n\n",
        also.len()
      ));
      for target in also {
        out.push_str(&format!(
          "- **{}** — `{}` — `{}` — distance {}, {}\n",
          target.severity,
          md_escape(&target.node.id),
          md_escape(&where_of_target(&target.node).unwrap_or_default()),
          target.distance,
          target.relation.clone().unwrap_or_default(),
        ));
      }
      out.push_str("\n</details>\n\n");
    }
  }

  if !response.changed.is_empty() {
    out.push_str(&format!(
      "<details><summary>Changed nodes ({})</summary>\n\n",
      response.changed.len()
    ));
    for node in &response.changed {
      out.push_str(&format!(
        "- `{}` — `{}`\n",
        md_escape(&node.id),
        md_escape(&where_of_target(node).unwrap_or_default())
      ));
    }
    out.push_str("\n</details>\n\n");
  }

  if !response.unmatched_files.is_empty() {
    out.push_str(&format!(
      "### Not matched ({})\n\n",
      response.unmatched_files.len()
    ));
    for input in &response.unmatched_files {
      out.push_str(&format!(
        "- `{}` — no nodes in the graph (not indexed, or deleted?)\n",
        md_escape(input)
      ));
    }
    out.push('\n');
  }

  if !response.unlinked.is_empty() {
    out.push_str(&format!(
      "### Incomplete paths ({})\n\n",
      response.unlinked.len()
    ));
    for item in &response.unlinked {
      out.push_str(&format!("- `{}` — {}\n", md_escape(&item.id), item.reason));
    }
    out.push('\n');
  }

  if summary.omitted_by_limit > 0 {
    out.push_str("### Limits\n\n");
    out.push_str(&format!(
      "- {} node(s) omitted by `--limit`\n\n",
      summary.omitted_by_limit
    ));
  }

  out.push_str(&format!(
    "> {}\n\nPossibly affected — not proof that nothing is affected.\n",
    IMPACT_ADVISORY
  ));
  if let Some(next) = &response.next_step {
    out.push_str(&format!("\n_Next:_ {next}\n"));
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn since_reference_becomes_a_three_dot_range() {
    assert_eq!(since_spec("origin/main"), "origin/main...HEAD");
    assert_eq!(since_spec("HEAD~2"), "HEAD~2...HEAD");
    assert_eq!(since_spec("HEAD~2..HEAD"), "HEAD~2..HEAD");
    assert_eq!(since_spec("main...feature"), "main...feature");
  }

  #[test]
  fn nul_output_splits_without_quoting() {
    assert_eq!(
      split_nul(b"src/users.ts\0src/\xd0\xbf\xd1\x83\xd1\x82\xd1\x8c.ts\0"),
      vec!["src/users.ts".to_owned(), "src/путь.ts".to_owned()]
    );
    assert_eq!(split_nul(b"\0"), Vec::<String>::new());
  }

  #[test]
  fn stdin_lines_skip_blanks_and_comments() {
    assert_eq!(
      parse_lines("src/users.ts\r\n\n# a comment\n  src/app.ts  \n"),
      vec!["src/users.ts".to_owned(), "src/app.ts".to_owned()]
    );
  }

  #[test]
  fn no_source_is_an_error() {
    let cwd = std::env::current_dir().unwrap();
    let args = ChangeArgs {
      files: &[],
      since: None,
      staged: false,
      working_tree: false,
      stdin: false,
    };
    let error = collect_change_set(&args, &cwd).unwrap_err();
    assert!(error.to_string().contains("--files"));
  }

  // --- P-06 gates and renderers -------------------------------------------

  fn node_ref(id: &str, kind: &str) -> NodeRef {
    NodeRef {
      id: id.to_owned(),
      kind: kind.to_owned(),
      name: Some(id.to_owned()),
      path: Some("src/app.ts".to_owned()),
      line: Some(1),
      call_line: None,
      confidence: None,
      fn_role: None,
      root: None,
    }
  }

  fn target(
    id: &str,
    kind: &str,
    severity: ImpactSeverity,
    distance: usize,
    relation: &str,
    confidence: Option<f32>,
  ) -> ImpactTarget {
    ImpactTarget {
      node: node_ref(id, kind),
      distance,
      via: vec!["fn:src/a.ts#seed".to_owned()],
      relation: Some(relation.to_owned()),
      via_kinds: vec![relation.to_owned()],
      severity,
      confidence,
      direction: "dependent".to_owned(),
      root: None,
      cross_repo: false,
      link_kind: None,
      link_confidence: None,
      via_links: Vec::new(),
    }
  }

  fn checklist_for(affected: &[ImpactTarget]) -> Vec<ImpactChecklistItem> {
    affected
      .iter()
      .take(ctxspan_core::DEFAULT_CHECKLIST_LIMIT)
      .enumerate()
      .map(|(index, item)| ImpactChecklistItem {
        rank: index + 1,
        node: item.node.clone(),
        severity: item.severity,
        distance: item.distance,
        direction: item.direction.clone(),
        relation: item.relation.clone(),
        confidence: item.confidence,
        via: item.via.clone(),
        cross_repo: item.cross_repo,
        via_links: item.via_links.clone(),
        why: format!(
          "{} {} at distance {} via {}",
          item.node.kind,
          item.direction,
          item.distance,
          item.relation.clone().unwrap_or_default()
        ),
      })
      .collect()
  }

  fn response_with(affected: Vec<ImpactTarget>) -> ImpactResponse {
    let mut summary = ctxspan_core::ImpactSummary {
      affected_nodes: affected.len(),
      worst_severity: affected.iter().map(|item| item.severity).max(),
      min_confidence: Some(0.7),
      median_confidence: Some(0.85),
      low_confidence_edges: 1,
      confidence_samples: affected
        .iter()
        .filter(|item| item.confidence.is_some())
        .count(),
      ..ctxspan_core::ImpactSummary::default()
    };
    for item in &affected {
      match item.severity {
        ImpactSeverity::Critical => summary.severity_counts.critical += 1,
        ImpactSeverity::High => summary.severity_counts.high += 1,
        ImpactSeverity::Medium => summary.severity_counts.medium += 1,
        ImpactSeverity::Low => summary.severity_counts.low += 1,
      }
    }
    let checklist = checklist_for(&affected);
    ImpactResponse {
      query: ImpactQuery::new(vec!["src/a.ts".to_owned()]),
      changed: vec![node_ref("fn:src/a.ts#seed", "fn")],
      affected,
      checklist,
      files: Vec::new(),
      unmatched_files: Vec::new(),
      excluded_test_files: Vec::new(),
      ambiguous_repo_files: Vec::new(),
      unlinked: Vec::new(),
      summary,
      advisory: IMPACT_ADVISORY.to_owned(),
      next_step: None,
      schema: ctxspan_core::IMPACT_SCHEMA.to_owned(),
      workspace: None,
    }
  }

  fn wide_fixture() -> ImpactResponse {
    let mut affected = Vec::new();
    for index in 0..4 {
      affected.push(target(
        &format!("route:GET /api/r{index}"),
        "route",
        ImpactSeverity::Critical,
        1,
        "HANDLES",
        Some(0.9),
      ));
    }
    for index in 0..2 {
      affected.push(target(
        &format!("table:public.t{index}"),
        "table",
        ImpactSeverity::High,
        3,
        "READS",
        Some(0.85),
      ));
    }
    for index in 0..3 {
      affected.push(target(
        &format!("component:src/C{index}.tsx#C{index}"),
        "component",
        ImpactSeverity::Medium,
        2,
        "CALLS",
        Some(0.7),
      ));
    }
    for index in 0..3 {
      affected.push(target(
        &format!("mod:src/m{index}"),
        "mod",
        ImpactSeverity::Low,
        1,
        "IMPORTS",
        None,
      ));
    }
    response_with(affected)
  }

  fn mark() -> IndexMark {
    IndexMark {
      index_age_seconds: Some(120),
      stale: false,
      reason: None,
    }
  }

  #[test]
  fn fail_on_gate_matches_levels_and_kinds() {
    let critical = target(
      "route:POST /api/users",
      "route",
      ImpactSeverity::Critical,
      1,
      "HANDLES",
      Some(0.9),
    );
    let medium = target(
      "component:src/RegisterForm.tsx#RegisterForm",
      "component",
      ImpactSeverity::Medium,
      2,
      "CALLS",
      Some(0.7),
    );
    let table = target(
      "table:public.users",
      "table",
      ImpactSeverity::High,
      2,
      "WRITES",
      Some(0.9),
    );
    let env = target(
      "env:DATABASE_URL",
      "env",
      ImpactSeverity::High,
      1,
      "READS",
      Some(0.9),
    );
    let ch_column = target(
      "ch_column:db.events.id",
      "ch_column",
      ImpactSeverity::Medium,
      2,
      "READS",
      Some(0.9),
    );

    assert!(FailOnGate::Critical.matches(&critical));
    assert!(!FailOnGate::Critical.matches(&medium));
    assert!(FailOnGate::High.matches(&critical));
    assert!(FailOnGate::High.matches(&table));
    assert!(!FailOnGate::High.matches(&medium));
    assert!(FailOnGate::Medium.matches(&critical));
    assert!(FailOnGate::Medium.matches(&medium));
    assert!(FailOnGate::Low.matches(&medium));

    assert!(FailOnGate::Api.matches(&critical));
    assert!(!FailOnGate::Api.matches(&table));
    assert!(FailOnGate::Data.matches(&table));
    assert!(FailOnGate::Data.matches(&ch_column));
    assert!(FailOnGate::Infra.matches(&env));
    assert!(FailOnGate::Route.matches(&critical));
    assert!(!FailOnGate::Route.matches(&table));
    assert!(FailOnGate::Env.matches(&env));
    assert!(!FailOnGate::Table.matches(&env));
  }

  #[test]
  fn gate_verdict_reports_count_and_sample() {
    let affected: Vec<ImpactTarget> = (0..8)
      .map(|index| {
        target(
          &format!("route:GET /api/r{index}"),
          "route",
          ImpactSeverity::Critical,
          1,
          "HANDLES",
          Some(0.9),
        )
      })
      .collect();
    let verdict = gate_verdict(&affected, &[FailOnGate::Critical]);
    assert_eq!(verdict.matched_count, 8);
    assert_eq!(verdict.sample.len(), 5);
    assert_eq!(verdict.worst_severity, Some(ImpactSeverity::Critical));

    let none = gate_verdict(&affected, &[FailOnGate::Collection]);
    assert_eq!(none.matched_count, 0);
    assert!(none.sample.is_empty());
  }

  #[test]
  fn render_text_groups_by_severity() {
    let response = wide_fixture();
    let text = render_text(&response, &mark());
    assert!(text.contains("what to check first (10)"), "{text}");
    for group in ["CRITICAL", "HIGH", "MEDIUM", "LOW"] {
      assert!(text.contains(group), "{group} missing:\n{text}");
    }
    assert!(text.contains("also affected (2)"), "{text}");
    assert!(text.contains("worst critical"), "{text}");
    assert!(text.contains("confidence: min 0.70"), "{text}");
    assert!(text.contains("severity:"), "{text}");
    assert!(text.contains("critical ="), "{text}");
    assert!(!text.contains("safe"));
    assert!(!text.contains("безопасно"));
  }

  #[test]
  fn render_markdown_checklist_and_details() {
    let response = wide_fixture();
    let text = render_markdown(&response, &mark());
    assert!(text.contains("### What to check first (10)"), "{text}");
    assert!(text.contains("| # | Severity | Node | Kind | Dist | Where | Via | Conf |"));
    assert!(
      text.contains("<details><summary>Also affected (2)</summary>"),
      "{text}"
    );
    assert!(text.contains("**Worst: critical**"), "{text}");
    assert!(text.contains("Changed nodes (1)"), "{text}");
    assert!(!text.contains("safe"));
    assert!(!text.contains("безопасно"));
  }
}
