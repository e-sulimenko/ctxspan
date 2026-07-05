use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use ctxspan_config::Config;
use ctxspan_core::Extractor;
use ctxspan_extract_rust::RustExtractor;

#[derive(Parser)]
#[command(
  name = "ctxspan",
  version,
  about = "Graph knowledge base for code and systems (MCP)"
)]
pub struct Cli {
  /// Path to ctxspan.yaml (default: ctxspan.yaml in indexed repo root)
  #[arg(long, global = true)]
  pub config: Option<PathBuf>,

  #[command(subcommand)]
  pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
  /// Scan a repository and build the graph
  Index {
    /// Repository root to index
    #[arg(default_value = ".")]
    path: PathBuf,
  },
  /// Find a symbol by name
  Find { name: String },
  /// List callers of a function
  Callers { name: String },
  /// List callees of a function
  Callees { name: String },
  /// List all references to a symbol
  References { name: String },
  /// Show graph statistics
  Stats,
  /// Run MCP server (stdio)
  Serve,
  /// Compare graph against a golden JSON file
  Check { file: PathBuf },
}

pub fn run() -> Result<()> {
  let cli = Cli::parse();
  let config_path = cli
    .config
    .clone()
    .unwrap_or_else(|| PathBuf::from("ctxspan.yaml"));
  let config_hint = config_path.display().to_string();
  let _ = Config::default();

  match cli.command {
    Command::Index { path } => stub(
      "index",
      &format!(
        "path={path:?}, config={config_hint}, extractor={}",
        RustExtractor.name()
      ),
    ),
    Command::Find { name } => stub("find", &format!("name={name}, config={config_hint}")),
    Command::Callers { name } => stub("callers", &format!("name={name}, config={config_hint}")),
    Command::Callees { name } => stub("callees", &format!("name={name}, config={config_hint}")),
    Command::References { name } => {
      stub("references", &format!("name={name}, config={config_hint}"))
    }
    Command::Stats => stub("stats", &format!("config={config_hint}")),
    Command::Serve => ctxspan_mcp::serve(),
    Command::Check { file } => stub("check", &format!("file={file:?}, config={config_hint}")),
  }
}

fn stub(command: &str, detail: &str) -> Result<()> {
  bail!("{command}: not implemented yet ({detail}). See docs/V0.1.md and docs/STATUS.md.");
}

#[cfg(test)]
mod tests {
  use super::*;
  use clap::CommandFactory;

  #[test]
  fn cli_debug_assert() {
    Cli::command().debug_assert();
  }
}
