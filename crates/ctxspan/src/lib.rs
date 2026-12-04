mod cli;
mod setup;
mod upgrade;
mod visualize;
mod watch;

use anyhow::Result;

pub use cli::{Cli, Command};

pub fn run() -> Result<()> {
  cli::run()
}
