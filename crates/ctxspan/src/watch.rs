use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::Result;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

const DEBOUNCE: Duration = Duration::from_millis(400);

/// True for paths the indexer must not treat as source edits.
pub fn watch_ignored(path: &Path) -> bool {
  path.components().any(|component| {
    matches!(
      component.as_os_str().to_str(),
      Some(".ctxspan" | ".git" | "target" | "node_modules")
    )
  })
}

/// Block until the watcher stops. `on_change` runs after a burst of relevant events.
pub fn watch_loop(root: &Path, mut on_change: impl FnMut() -> Result<()>) -> Result<()> {
  let (tx, rx) = mpsc::channel();
  let mut watcher: RecommendedWatcher = notify::recommended_watcher(tx)?;
  watcher.watch(root, RecursiveMode::Recursive)?;
  eprintln!(
    "watching {} — incremental index after changes, Ctrl-C to stop",
    root.display()
  );

  loop {
    let event = match rx.recv() {
      Ok(event) => event,
      Err(_) => return Ok(()),
    };
    let Ok(event) = event else {
      continue;
    };
    if !relevant(&event) {
      continue;
    }
    let deadline = Instant::now() + DEBOUNCE;
    loop {
      let left = deadline.saturating_duration_since(Instant::now());
      if left.is_zero() {
        break;
      }
      match rx.recv_timeout(left) {
        Ok(Ok(next)) => {
          let _ = next;
        }
        Ok(Err(_)) => {}
        Err(RecvTimeoutError::Timeout) => break,
        Err(RecvTimeoutError::Disconnected) => return Ok(()),
      }
    }
    if let Err(err) = on_change() {
      eprintln!("index failed: {err:#}");
    }
  }
}

fn relevant(event: &Event) -> bool {
  if matches!(event.kind, EventKind::Access(_)) {
    return false;
  }
  event.paths.iter().any(|path| !watch_ignored(path))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ignores_index_output_and_vendor_trees() {
    assert!(watch_ignored(Path::new("/repo/.ctxspan/graph.db")));
    assert!(watch_ignored(Path::new("/repo/target/debug/ctxspan")));
    assert!(watch_ignored(Path::new("/repo/node_modules/pg/index.js")));
    assert!(watch_ignored(Path::new("/repo/.git/index")));
    assert!(!watch_ignored(Path::new("/repo/src/lib.rs")));
  }
}
