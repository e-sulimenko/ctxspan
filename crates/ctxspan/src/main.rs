use anyhow::Result;

fn main() -> Result<()> {
  // Piping into `head`/`less` closes stdout early. The Rust runtime ignores
  // SIGPIPE, so the next print panics with a broken-pipe error mid-report.
  // Restore the default so the process exits quietly like other CLIs.
  #[cfg(unix)]
  unsafe {
    libc::signal(libc::SIGPIPE, libc::SIG_DFL);
  }
  ctxspan::run()
}
