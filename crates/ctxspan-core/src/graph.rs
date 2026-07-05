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
}
