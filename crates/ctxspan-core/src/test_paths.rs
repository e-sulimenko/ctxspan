use crate::graph::Node;

/// Paths that hold test code: `tests/`, `test/`, `e2e/`, `cypress/`, `testdata/`,
/// `/__tests__/`, `/__mocks__/`, `/__snapshots__/`, `.spec.`, `.test.`,
/// `.e2e-spec.`, `_test.go`, `_test.rs`. Case-insensitive; `None` is not a test path.
///
/// Inline tests (`#[cfg(test)] mod tests`, `describe(...)` in a production file)
/// cannot be told apart by path and stay in the graph — a known limit of a
/// path-based filter, not a regression.
pub fn is_test_source_path(path: Option<&str>) -> bool {
  let Some(path) = path else {
    return false;
  };
  let lower = path.to_ascii_lowercase();
  lower.starts_with("tests/")
    || lower.contains("/tests/")
    || lower.starts_with("test/")
    || lower.contains("/test/")
    || lower.starts_with("e2e/")
    || lower.contains("/e2e/")
    || lower.starts_with("cypress/")
    || lower.contains("/cypress/")
    || lower.starts_with("testdata/")
    || lower.contains("/testdata/")
    || lower.starts_with("__tests__/")
    || lower.contains("/__tests__/")
    || lower.starts_with("__mocks__/")
    || lower.contains("/__mocks__/")
    || lower.starts_with("__snapshots__/")
    || lower.contains("/__snapshots__/")
    || lower.contains(".spec.")
    || lower.contains(".test.")
    || lower.contains(".e2e-spec.")
    || lower.ends_with("_test.go")
    || lower.ends_with("_test.rs")
}

/// Same filter, applied to the path recorded on a graph node.
pub fn is_test_node(node: &Node) -> bool {
  is_test_source_path(node.path.as_deref())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn detects_spec_test_and_mock_paths() {
    assert!(is_test_source_path(Some("src/x.spec.ts")));
    assert!(is_test_source_path(Some("src/x.test.js")));
    assert!(is_test_source_path(Some("tests/x.ts")));
    assert!(is_test_source_path(Some("a/tests/x.ts")));
    assert!(is_test_source_path(Some("a/__tests__/x.ts")));
    assert!(is_test_source_path(Some("a/__mocks__/x.ts")));
    assert!(!is_test_source_path(Some("src/users.ts")));
    assert!(!is_test_source_path(None));
  }

  #[test]
  fn detects_e2e_cypress_and_fixture_dirs() {
    assert!(is_test_source_path(Some("e2e/checkout.e2e-spec.ts")));
    assert!(is_test_source_path(Some("src/e2e/checkout.ts")));
    assert!(is_test_source_path(Some("src/app.e2e-spec.ts")));
    assert!(is_test_source_path(Some("test/app.ts")));
    assert!(is_test_source_path(Some("src/test/app.ts")));
    assert!(is_test_source_path(Some("cypress/support/index.ts")));
    assert!(is_test_source_path(Some("__snapshots__/x.snap")));
    assert!(is_test_source_path(Some("src/__snapshots__/x.snap")));
    assert!(is_test_source_path(Some("src/testdata/seed.json")));
    assert!(is_test_source_path(Some("pkg/users_test.go")));
    assert!(is_test_source_path(Some("src/users_test.rs")));
  }

  #[test]
  fn does_not_match_lookalike_paths() {
    assert!(!is_test_source_path(Some("src/test-helpers.ts")));
    assert!(!is_test_source_path(Some("src/latest.ts")));
    assert!(!is_test_source_path(Some("contest/app.ts")));
    assert!(!is_test_source_path(Some("src/cypress.config.ts")));
    assert!(!is_test_source_path(Some("src/testing/index.ts")));
  }
}
