//! TTY-only progress rendering for `index`.
//!
//! `render` is a pure function (unit-tested); the background thread only reads
//! [`ProgressState`] snapshots. Non-TTY / quiet / CI never start the thread, so
//! CI logs stay byte-for-byte unchanged.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ctxspan_core::{ProgressSnapshot, ProgressState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressMode {
  Auto,
  Always,
  Never,
}

impl ProgressMode {
  pub fn enabled(self, quiet: bool) -> bool {
    if quiet {
      return false;
    }
    match self {
      ProgressMode::Never => false,
      ProgressMode::Always => true,
      ProgressMode::Auto => std::io::stderr().is_terminal() && !ci_env(),
    }
  }
}

fn ci_env() -> bool {
  std::env::var_os("CI").is_some() || std::env::var_os("CTXSPAN_CI").is_some()
}

fn term_dumb() -> bool {
  std::env::var("TERM").is_ok_and(|term| term == "dumb")
}

/// One progress line, or `None` before the first extractor starts.
pub fn render(snapshot: &ProgressSnapshot, elapsed_ms: u128, term_dumb: bool) -> Option<String> {
  if snapshot.extractor_index == 0 {
    return None;
  }
  let total = snapshot.extractor_total.max(1);
  let files_total = snapshot.files_total;
  let done = snapshot.files_done.min(files_total);
  let percent = done
    .saturating_mul(100)
    .checked_div(files_total)
    .unwrap_or(100);
  let body = format!(
    "index [{}/{} {}] {}/{} files ({}%) {:.1}s",
    snapshot.extractor_index,
    total,
    snapshot.extractor_name,
    done,
    files_total,
    percent,
    elapsed_ms as f64 / 1000.0
  );
  if term_dumb {
    Some(body)
  } else {
    Some(format!("\r{body}\x1b[K"))
  }
}

pub fn clear(term_dumb: bool) -> &'static str {
  if term_dumb {
    "\r"
  } else {
    "\r\x1b[K"
  }
}

/// Background renderer: 10 Hz, stderr only. Dropping / calling [`Self::stop`]
/// clears the line. A panicking renderer can never break `index`.
pub struct ProgressRenderer {
  stop: Arc<AtomicBool>,
  handle: Option<JoinHandle<()>>,
}

impl ProgressRenderer {
  pub fn start(state: Arc<ProgressState>, enabled: bool) -> Self {
    if !enabled {
      return Self {
        stop: Arc::new(AtomicBool::new(true)),
        handle: None,
      };
    }
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let handle = std::thread::Builder::new()
      .name("ctxspan-progress".to_owned())
      .spawn(move || {
        let started = Instant::now();
        let dumb = term_dumb();
        let mut last = String::new();
        while !thread_stop.load(Ordering::Relaxed) {
          if let Some(line) = render(&state.snapshot(), started.elapsed().as_millis(), dumb) {
            if line != last {
              let mut stderr = std::io::stderr().lock();
              let _ = write!(stderr, "{line}");
              let _ = stderr.flush();
              last = line;
            }
          }
          std::thread::sleep(Duration::from_millis(100));
        }
        if !last.is_empty() {
          let mut stderr = std::io::stderr().lock();
          let _ = write!(stderr, "{}", clear(dumb));
          let _ = stderr.flush();
        }
      })
      .ok();
    Self { stop, handle }
  }

  pub fn stop(mut self) {
    self.stop.store(true, Ordering::Relaxed);
    if let Some(handle) = self.handle.take() {
      let _ = handle.join();
    }
  }
}

impl Drop for ProgressRenderer {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Relaxed);
    if let Some(handle) = self.handle.take() {
      let _ = handle.join();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn snapshot(index: usize, name: &str, done: usize, total: usize) -> ProgressSnapshot {
    ProgressSnapshot {
      extractor_index: index,
      extractor_total: 21,
      extractor_name: name.to_owned(),
      files_done: done,
      files_total: total,
    }
  }

  #[test]
  fn render_before_start_is_none() {
    assert!(render(&snapshot(0, "", 0, 0), 0, false).is_none());
  }

  #[test]
  fn tty_line_has_carriage_return_and_erase() {
    let line = render(&snapshot(7, "typescript-core", 812, 1567), 6400, false).unwrap();
    assert!(line.starts_with('\r'), "{line:?}");
    assert!(line.contains("index [7/21 typescript-core] 812/1567 files (51%) 6.4s"));
    assert!(line.ends_with("\x1b[K"));
  }

  #[test]
  fn dumb_terminal_has_no_escape_codes() {
    let line = render(&snapshot(1, "rust-core", 3, 3), 100, true).unwrap();
    assert!(!line.contains('\u{1b}'));
    assert_eq!(line, "index [1/21 rust-core] 3/3 files (100%) 0.1s");
    assert_eq!(clear(true), "\r");
    assert_eq!(clear(false), "\r\x1b[K");
  }

  #[test]
  fn quiet_and_never_disable_progress() {
    assert!(!ProgressMode::Never.enabled(false));
    assert!(!ProgressMode::Always.enabled(true));
    assert!(!ProgressMode::Auto.enabled(true));
  }
}
