#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
  pub id: String,
  pub kind: String,
  pub name: Option<String>,
  pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
  pub src: String,
  pub dst: String,
  pub kind: String,
  pub confidence: f32,
  pub source_extractor: Option<String>,
}

impl Edge {
  pub fn new(
    src: impl Into<String>,
    dst: impl Into<String>,
    kind: impl Into<String>,
    confidence: f32,
  ) -> Self {
    Self {
      src: src.into(),
      dst: dst.into(),
      kind: kind.into(),
      confidence,
      source_extractor: None,
    }
  }
}
