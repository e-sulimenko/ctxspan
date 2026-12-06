#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
  pub id: String,
  pub kind: String,
  pub name: Option<String>,
  pub path: Option<String>,
  /// 1-based line of the symbol in `path`.
  pub line: Option<u32>,
}

/// Tree-sitter row is 0-based. Agents open a 1-based line.
pub fn line_number(row: usize) -> u32 {
  u32::try_from(row.saturating_add(1)).unwrap_or(u32::MAX)
}

/// `gql:Type.root` — the client-visible operation contract (ADR-034).
///
/// Nested operation fields (`gql:Type.root.field`, ADR-035) are implementation
/// detail: coverage holes, `no_resolver` reasons and workspace roles are
/// decided by the root only.
pub fn is_root_gql_id(id: &str) -> bool {
  let Some(qualifier) = id.strip_prefix("gql:") else {
    return false;
  };
  qualifier.matches('.').count() == 1
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
  pub src: String,
  pub dst: String,
  pub kind: String,
  pub confidence: f32,
  pub source_extractor: Option<String>,
  /// File that contains the evidence for this edge (call site, route literal).
  pub source_path: Option<String>,
  /// 1-based line of that evidence.
  pub source_line: Option<u32>,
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
      source_path: None,
      source_line: None,
    }
  }

  pub fn observed(mut self, path: impl Into<String>, line: u32) -> Self {
    self.source_path = Some(path.into());
    self.source_line = Some(line);
    self
  }
}

#[cfg(test)]
mod tests {
  use super::is_root_gql_id;

  #[test]
  fn root_gql_ids_are_two_segment() {
    assert!(is_root_gql_id("gql:Query.job"));
    assert!(is_root_gql_id("gql:Mutation.audienceQuery"));
    assert!(is_root_gql_id("gql:Subscription.job"));
    assert!(!is_root_gql_id("gql:Query.job.list"));
    assert!(!is_root_gql_id("gql:Mutation.a.b.c"));
    assert!(!is_root_gql_id("gql:Query"));
    assert!(!is_root_gql_id("route:GET /x"));
    assert!(!is_root_gql_id("gql_op:Query.job"));
  }
}
