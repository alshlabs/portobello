use std::env;
use std::path::PathBuf;

/// Returns `$PORTOBELLO_HOME`, or `<current_dir>/.portobello` when it isn't set.
pub fn portobello_home() -> anyhow::Result<PathBuf> {
  if let Some(home) = env::var_os("PORTOBELLO_HOME").filter(|home| !home.is_empty()) {
    return Ok(std::path::absolute(home)?);
  }
  Ok(env::current_dir()?.join(".portobello"))
}

/// Returns the folder a command keeps its own files in: `<PORTOBELLO_HOME>/<name>`.
pub fn cmd_home(name: &str) -> anyhow::Result<PathBuf> {
  Ok(portobello_home()?.join(name))
}
