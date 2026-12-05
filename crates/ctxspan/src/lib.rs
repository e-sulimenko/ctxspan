mod cli;
mod doctor;
mod extractors_cmd;
mod impact;
mod index_progress;
pub mod registry;
mod setup;
mod upgrade;
mod visualize;
mod watch;
mod workspace;

use anyhow::Result;

pub use cli::{Cli, Command};

pub fn run() -> Result<()> {
  cli::run()
}
