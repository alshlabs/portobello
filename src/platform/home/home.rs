use std::env;
use std::path::PathBuf;

/// Returns `$PORTOBELLO_HOME`, or `<exe_dir>/.portobello` when it isn't set.
pub fn portobello_home() -> anyhow::Result<PathBuf> {
  if let Some(home) = env::var_os("PORTOBELLO_HOME").filter(|home| !home.is_empty()) {
    return Ok(std::path::absolute(home)?);
  }
  let exe = dunce::canonicalize(env::current_exe()?)?;
  let dir = exe
    .parent()
    .ok_or_else(|| anyhow::anyhow!("no directory for {}", exe.display()))?;
  Ok(dir.join(".portobello"))
}

/// Returns the folder a command keeps its own files in: `<PORTOBELLO_HOME>/<name>`.
pub fn cmd_home(name: &str) -> anyhow::Result<PathBuf> {
  Ok(portobello_home()?.join(name))
}

#[cfg(all(test, windows))]
mod tests {
  use super::portobello_home;

  #[test]
  fn home_is_not_a_verbatim_path() -> anyhow::Result<()> {
    let home = portobello_home()?;
    assert!(
      !home.to_string_lossy().starts_with(r"\\?\"),
      "{}",
      home.display()
    );
    Ok(())
  }
}
