//! Deterministic file-level parallelism for extractors.
//!
//! Only the CPU part (read/parse/extract per file) is parallel; merging, linking
//! and SQLite writes stay on the calling thread. Results are returned in input
//! order, so `--jobs` can never change the graph.

use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;

use crate::progress::ProgressState;

/// Below this many files a pool costs more than it saves (fixtures, incremental).
///
/// The plan proposed 64; measured on the ctxspan repo (47 TS files, ~150 Rust
/// files) 64 left the per-extractor parse phase sequential and cost ~4 s of the
/// 8 s budget. 32 still keeps every fixture (`fixtures/*`, max 20 source files)
/// on the zero-overhead path.
pub const MIN_PARALLEL_FILES: usize = 32;
/// Never split into chunks smaller than this.
pub const MIN_CHUNK: usize = 8;
/// Hard ceiling for `--jobs` and config values.
pub const MAX_JOBS: usize = 64;
/// Default auto ceiling: memory grows roughly linearly with the number of
/// in-flight trees, so auto stops at 8 even on bigger machines.
pub const MAX_AUTO_JOBS: usize = 8;

/// Marker for a panic caught per file. The indexer keeps the existing
/// `partial` / `failures` contract and reports it as `panicked: true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanicError {
  pub message: String,
  pub file: Option<String>,
}

impl fmt::Display for PanicError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match &self.file {
      Some(file) => write!(f, "panicked on {file}: {}", self.message),
      None => write!(f, "panicked: {}", self.message),
    }
  }
}

impl std::error::Error for PanicError {}

/// `0` means auto; values above [`MAX_JOBS`] are clamped.
pub fn effective_jobs(requested: usize) -> usize {
  if requested == 0 {
    let cores = std::thread::available_parallelism()
      .map(|n| n.get())
      .unwrap_or(1);
    cores.clamp(1, MAX_AUTO_JOBS)
  } else {
    requested.clamp(1, MAX_JOBS)
  }
}

/// Contiguous `[start, end)` ranges, in input order. Chunk count is capped so
/// each chunk keeps at least [`MIN_CHUNK`] files.
pub fn chunk_ranges(len: usize, jobs: usize) -> Vec<(usize, usize)> {
  if len == 0 {
    return Vec::new();
  }
  let jobs = effective_jobs(jobs);
  if jobs <= 1 || len < MIN_PARALLEL_FILES {
    return vec![(0, len)];
  }
  let jobs = jobs.min(len / MIN_CHUNK).max(1);
  let base = len / jobs;
  let rem = len % jobs;
  let mut out = Vec::with_capacity(jobs);
  let mut start = 0;
  for i in 0..jobs {
    let size = base + usize::from(i < rem);
    out.push((start, start + size));
    start += size;
  }
  out
}

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
  if let Some(message) = payload.downcast_ref::<&str>() {
    (*message).to_owned()
  } else if let Some(message) = payload.downcast_ref::<String>() {
    message.clone()
  } else {
    "panicked".to_owned()
  }
}

/// Run `f` over `files` and return values in **input order**.
///
/// * `jobs == 1` or fewer than [`MIN_PARALLEL_FILES`] files: plain loop, no threads.
/// * Parallel: contiguous chunks joined in chunk order, so concatenation is the
///   input order.
/// * Errors and panics are reported for the **lowest file index**, not "whichever
///   thread finished first", keeping messages reproducible.
pub fn map_files_ordered<T, F>(
  jobs: usize,
  files: &[PathBuf],
  progress: Option<&Arc<ProgressState>>,
  f: F,
) -> Result<Vec<T>>
where
  T: Send,
  F: Fn(usize, &Path) -> Result<T> + Sync,
{
  let ranges = chunk_ranges(files.len(), jobs);
  if ranges.len() <= 1 {
    let mut out = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
      let value =
        catch_unwind(AssertUnwindSafe(|| f(index, file.as_path()))).map_err(|payload| {
          PanicError {
            message: panic_text(payload),
            file: Some(file.display().to_string()),
          }
        })??;
      out.push(value);
      if let Some(progress) = progress {
        progress.file_done();
      }
    }
    return Ok(out);
  }

  let parts: Vec<Vec<(usize, Result<T>)>> = std::thread::scope(|scope| {
    let mut handles = Vec::with_capacity(ranges.len());
    for &(start, end) in &ranges {
      let f = &f;
      let progress = progress.cloned();
      handles.push(scope.spawn(move || {
        let mut out: Vec<(usize, Result<T>)> = Vec::with_capacity(end - start);
        for (offset, file) in files[start..end].iter().enumerate() {
          let index = start + offset;
          let value =
            catch_unwind(AssertUnwindSafe(|| f(index, file.as_path()))).map_err(|payload| {
              anyhow::Error::new(PanicError {
                message: panic_text(payload),
                file: Some(file.display().to_string()),
              })
            });
          let value = match value {
            Ok(inner) => inner,
            Err(err) => Err(err),
          };
          let failed = value.is_err();
          out.push((index, value));
          if let Some(progress) = &progress {
            progress.file_done();
          }
          if failed {
            break;
          }
        }
        out
      }));
    }
    handles
      .into_iter()
      .map(|handle| match handle.join() {
        Ok(part) => part,
        Err(payload) => vec![(
          usize::MAX,
          Err(anyhow::Error::new(PanicError {
            message: panic_text(payload),
            file: None,
          })),
        )],
      })
      .collect()
  });

  let mut values = Vec::with_capacity(files.len());
  let mut first_error: Option<(usize, anyhow::Error)> = None;
  // Chunks are contiguous and joined in order, so indices arrive ascending.
  for (index, value) in parts.into_iter().flatten() {
    match value {
      Ok(value) => values.push((index, value)),
      Err(err) => {
        if first_error
          .as_ref()
          .is_none_or(|(current, _)| index < *current)
        {
          first_error = Some((index, err));
        }
      }
    }
  }
  if let Some((_, err)) = first_error {
    return Err(err);
  }
  values.sort_by_key(|(index, _)| *index);
  Ok(values.into_iter().map(|(_, value)| value).collect())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::atomic::{AtomicUsize, Ordering};

  fn files(n: usize) -> Vec<PathBuf> {
    (0..n).map(|i| PathBuf::from(format!("f{i}.txt"))).collect()
  }

  #[test]
  fn order_is_input_order() {
    let files = files(200);
    for jobs in [1, 2, 8] {
      let out = map_files_ordered(jobs, &files, None, |index, file| {
        Ok((index, file.to_string_lossy().into_owned()))
      })
      .unwrap();
      let expected: Vec<(usize, String)> = files
        .iter()
        .enumerate()
        .map(|(index, file)| (index, file.to_string_lossy().into_owned()))
        .collect();
      assert_eq!(out, expected, "jobs={jobs}");
    }
  }

  #[test]
  fn small_input_does_not_spawn_a_pool() {
    let small = files(MIN_PARALLEL_FILES - 1);
    let threads = AtomicUsize::new(0);
    map_files_ordered(8, &small, None, |_, _| {
      threads.fetch_add(1, Ordering::Relaxed);
      Ok(())
    })
    .unwrap();
    assert_eq!(threads.load(Ordering::Relaxed), small.len());
    assert_eq!(chunk_ranges(small.len(), 8), vec![(0, small.len())]);
  }

  #[test]
  fn chunks_are_contiguous_and_cover_everything() {
    let ranges = chunk_ranges(1000, 8);
    assert_eq!(ranges.first().unwrap().0, 0);
    assert_eq!(ranges.last().unwrap().1, 1000);
    for pair in ranges.windows(2) {
      assert_eq!(pair[0].1, pair[1].0);
    }
  }

  #[test]
  fn error_picks_lowest_file_index() {
    let files = files(320);
    let err = map_files_ordered(4, &files, None, |index, _| {
      if index == 300 {
        anyhow::bail!("late error");
      }
      if index == 40 {
        anyhow::bail!("early error");
      }
      Ok(())
    })
    .unwrap_err();
    assert!(err.to_string().contains("early error"), "{err}");
  }

  #[test]
  fn panic_is_reported_with_file_name() {
    let files = files(100);
    let err = map_files_ordered(4, &files, None, |index, _| {
      if index == 77 {
        panic!("boom");
      }
      Ok(())
    })
    .unwrap_err();
    assert!(err.to_string().contains("f77.txt"), "{err}");
    assert!(err.downcast_ref::<PanicError>().is_some());
  }
}
