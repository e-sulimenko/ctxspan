use anyhow::Result;
use ctxspan_core::{ExtractContext, ExtractResult, Extractor};

#[derive(Debug, Default, Clone, Copy)]
pub struct RustExtractor;

impl Extractor for RustExtractor {
  fn name(&self) -> &str {
    "rust-core"
  }

  fn extract(&self, _ctx: &ExtractContext) -> Result<ExtractResult> {
    anyhow::bail!("rust-core: not implemented yet. See docs/EXTRACTORS.md.")
  }
}
