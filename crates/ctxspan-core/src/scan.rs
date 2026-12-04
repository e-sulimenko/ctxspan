/// Byte index of `keyword` in `haystack`.
///
/// ASCII case is ignored. The index is into `haystack` itself, so
/// `haystack[idx + keyword.len()..]` stays on a char boundary when `keyword` is ASCII.
/// `to_uppercase().find` is not that index: some letters change their UTF-8 length.
pub fn find_ascii_ignore_case(haystack: &str, keyword: &str) -> Option<usize> {
  if keyword.is_empty() {
    return Some(0);
  }
  let n = keyword.len();
  let mut i = 0;
  while i < haystack.len() {
    if let Some(slice) = haystack.get(i..i + n) {
      if slice.eq_ignore_ascii_case(keyword) {
        return Some(i);
      }
    }
    let step = haystack[i..]
      .chars()
      .next()
      .map(|c| c.len_utf8())
      .unwrap_or(1);
    i += step;
  }
  None
}

/// Remainder after `keyword` when `haystack` starts with it. ASCII case is ignored.
pub fn strip_ascii_ignore_case<'a>(haystack: &'a str, keyword: &str) -> Option<&'a str> {
  let prefix = haystack.get(..keyword.len())?;
  if prefix.eq_ignore_ascii_case(keyword) {
    Some(&haystack[keyword.len()..])
  } else {
    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn keyword_after_a_char_whose_uppercase_shrinks() {
    let sql = "ſCREATE TABLE users (id INT)";
    let idx = find_ascii_ignore_case(sql, "CREATE TABLE").unwrap();
    assert!(sql[idx..].starts_with("CREATE TABLE"));
  }
}
