mod server;

use std::path::Path;

use anyhow::{bail, Result};
use ctxspan_config::Config;
use ctxspan_core::GraphSession;

pub fn serve(config_path: &Path) -> Result<()> {
  if !config_path.exists() {
    bail!(
      "config not found at {}; run `ctxspan init` first",
      config_path.display()
    );
  }

  let config = Config::load(config_path)?;
  let graph_path = config.graph_db_path(config_path);
  let session = GraphSession::open(&graph_path)?;
  let server = server::CtxspanServer::new(session);

  let runtime = tokio::runtime::Runtime::new()?;
  runtime.block_on(server::run_stdio(server))
}
