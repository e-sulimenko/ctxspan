mod server;

use std::path::Path;

use anyhow::Result;
use ctxspan_core::MultiGraph;

pub fn serve(config_paths: &[impl AsRef<Path>]) -> Result<()> {
  let paths: Vec<_> = config_paths
    .iter()
    .map(|p| p.as_ref().to_path_buf())
    .collect();
  let graphs = MultiGraph::open(&paths)?;
  let server = server::CtxspanServer::new(graphs);

  let runtime = tokio::runtime::Runtime::new()?;
  runtime.block_on(server::run_stdio(server))
}
