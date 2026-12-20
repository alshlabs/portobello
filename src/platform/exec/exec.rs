use std::convert::Infallible;
use std::process::Command;

/// Replaces this process with cmd, like `exec` in the shell, so signals, the
/// terminal and the exit code all belong to cmd directly.
/// It only returns on failure.
#[cfg(unix)]
pub fn exec(cmd: &mut Command) -> anyhow::Result<Infallible> {
  use std::os::unix::process::CommandExt;
  Err(cmd.exec().into())
}

/// Starts cmd as a child (Windows has no exec) and exits with its code.
/// It only returns on failure to start.
#[cfg(windows)]
pub fn exec(cmd: &mut Command) -> anyhow::Result<Infallible> {
  // Ctrl+C reaches the child through the shared console; don't let it kill us first
  ctrlc::set_handler(|| {})?;
  let status = cmd.status()?;
  std::process::exit(status.code().unwrap_or(1));
}
