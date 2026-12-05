//! Shared progress counters for `index`.
//!
//! The indexer and extractors only bump atomics; rendering (TTY, 10 Hz) lives in
//! the CLI so core stays free of terminal concerns. On non-TTY nothing is ever
//! printed and this struct costs a few atomic stores.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressSnapshot {
  /// 1-based extractor position (0 before the first extractor starts).
  pub extractor_index: usize,
  pub extractor_total: usize,
  pub extractor_name: String,
  pub files_done: usize,
  /// Files this extractor is expected to touch.
  pub files_total: usize,
}

#[derive(Debug, Default)]
pub struct ProgressState {
  extractor_index: AtomicUsize,
  extractor_total: AtomicUsize,
  files_done: AtomicUsize,
  files_total: AtomicUsize,
  extractor_name: Mutex<String>,
}

impl ProgressState {
  pub fn new() -> Self {
    Self::default()
  }

  pub fn begin_extractor(&self, index: usize, total: usize, name: &str, files: usize) {
    self.extractor_index.store(index, Ordering::Relaxed);
    self.extractor_total.store(total, Ordering::Relaxed);
    self.files_done.store(0, Ordering::Relaxed);
    self.files_total.store(files, Ordering::Relaxed);
    if let Ok(mut label) = self.extractor_name.lock() {
      label.clear();
      label.push_str(name);
    }
  }

  pub fn file_done(&self) {
    self.files_done.fetch_add(1, Ordering::Relaxed);
  }

  /// An extractor that does not report per file (or just finished) counts its
  /// whole file set as done.
  pub fn finish_extractor(&self) {
    let total = self.files_total.load(Ordering::Relaxed);
    self.files_done.store(total, Ordering::Relaxed);
  }

  pub fn snapshot(&self) -> ProgressSnapshot {
    ProgressSnapshot {
      extractor_index: self.extractor_index.load(Ordering::Relaxed),
      extractor_total: self.extractor_total.load(Ordering::Relaxed),
      extractor_name: self
        .extractor_name
        .lock()
        .map(|label| label.clone())
        .unwrap_or_default(),
      files_done: self.files_done.load(Ordering::Relaxed),
      files_total: self.files_total.load(Ordering::Relaxed),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn snapshot_tracks_extractor_and_files() {
    let state = ProgressState::new();
    state.begin_extractor(3, 21, "typescript-core", 10);
    state.file_done();
    state.file_done();
    let snapshot = state.snapshot();
    assert_eq!(snapshot.extractor_index, 3);
    assert_eq!(snapshot.extractor_total, 21);
    assert_eq!(snapshot.extractor_name, "typescript-core");
    assert_eq!(snapshot.files_done, 2);
    assert_eq!(snapshot.files_total, 10);
    state.finish_extractor();
    assert_eq!(state.snapshot().files_done, 10);
  }
}
