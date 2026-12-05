mod server;

use anyhow::Result;
use ctxspan_core::{GraphMeta, MultiGraph};

pub fn serve(config_paths: &[impl AsRef<std::path::Path>]) -> Result<()> {
  let paths: Vec<_> = config_paths
    .iter()
    .map(|p| p.as_ref().to_path_buf())
    .collect();
  let graphs = MultiGraph::open(&paths)?;
  serve_graphs(graphs)
}

pub fn serve_metas(metas: Vec<GraphMeta>) -> Result<()> {
  let graphs = MultiGraph::open_metas(metas)?;
  serve_graphs(graphs)
}

/// `serve --workspace`: open every workspace repo and attach the workspace so
/// `impact` crosses repo boundaries by default.
pub fn serve_metas_with_workspace(
  metas: Vec<GraphMeta>,
  workspace: Option<(
    ctxspan_config::workspace::WorkspaceConfig,
    std::path::PathBuf,
  )>,
) -> Result<()> {
  let mut graphs = MultiGraph::open_metas(metas)?;
  if let Some((config, config_path)) = workspace {
    graphs.attach_workspace(config, config_path)?;
  }
  serve_graphs(graphs)
}

fn serve_graphs(graphs: MultiGraph) -> Result<()> {
  let server = server::CtxspanServer::new(graphs);

  let runtime = tokio::runtime::Runtime::new()?;
  runtime.block_on(server::run_stdio(server))
}
