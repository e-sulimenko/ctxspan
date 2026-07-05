mod cli;

use anyhow::Result;

pub use cli::{Cli, Command};

pub fn run() -> Result<()> {
  cli::run()
}
