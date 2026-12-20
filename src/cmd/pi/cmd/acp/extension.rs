use std::fs;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use include_dir::Dir;
use include_dir::File;
use include_dir::include_dir;
use sha2::Digest;
use sha2::Sha256;

/// The pi extension `pi acp` loads; `index.ts` is its entry point.
static EXTENSION: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/src/cmd/pi/cmd/acp/extension");

const PREFIX: &str = "extension-";

/// Installs the embedded extension into `<acp_dir>/extension-<hash>/` unless it is there
/// already, removes other versions, and returns its folder.
pub fn install(acp_dir: &Path) -> anyhow::Result<PathBuf> {
  install_dir(&EXTENSION, acp_dir)
}

fn install_dir(
  dir: &Dir<'_>,
  acp_dir: &Path,
) -> anyhow::Result<PathBuf> {
  let mut files = Vec::new();
  collect(dir, &mut files);
  files.sort_by_key(|file| file.path());

  let mut hasher = Sha256::new();
  for file in &files {
    let path = file.path();
    // Embedded paths come from our own tree, but are joined onto a real folder
    if !path
      .components()
      .all(|part| matches!(part, Component::Normal(_)))
    {
      anyhow::bail!("unsafe extension path {}", path.display());
    }
    hasher.update(path.to_string_lossy().as_bytes());
    hasher.update([0]);
    hasher.update(file.contents().len().to_le_bytes());
    hasher.update(file.contents());
  }
  let digest = hasher.finalize();
  let hash: [u8; 8] = digest
    .get(..8)
    .and_then(|bytes| bytes.try_into().ok())
    .context("hash the extension")?;
  let name = format!("{PREFIX}{:016x}", u64::from_be_bytes(hash));
  let target = acp_dir.join(&name);

  if !target
    .try_exists()
    .with_context(|| format!("check {}", target.display()))?
  {
    fs::create_dir_all(acp_dir).with_context(|| format!("create {}", acp_dir.display()))?;
    let staging = tempfile::Builder::new()
      .prefix(".extension-")
      .tempdir_in(acp_dir)
      .with_context(|| format!("create a folder in {}", acp_dir.display()))?;
    for file in &files {
      let path = staging.path().join(file.path());
      if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
      }
      fs::write(&path, file.contents()).with_context(|| format!("write {}", path.display()))?;
    }
    // A concurrent start may win the rename; its copy is identical
    if let Err(e) = fs::rename(staging.path(), &target)
      && !target.try_exists()?
    {
      return Err(e).with_context(|| format!("install {}", target.display()));
    }
  }

  // Best effort: a running older `pi acp` reinstalls its own version before its next spawn
  for entry in fs::read_dir(acp_dir)
    .with_context(|| format!("read {}", acp_dir.display()))?
    .flatten()
  {
    let file_name = entry.file_name();
    let file_name = file_name.to_string_lossy();
    if file_name.starts_with(PREFIX)
      && file_name != name
      && let Err(e) = fs::remove_dir_all(entry.path())
    {
      eprintln!("pi acp: remove {}: {e}", entry.path().display());
    }
  }
  Ok(target)
}

fn collect<'a>(
  dir: &'a Dir<'a>,
  files: &mut Vec<&'a File<'a>>,
) {
  files.extend(dir.files());
  for sub in dir.dirs() {
    collect(sub, files);
  }
}

#[cfg(test)]
mod tests {
  use include_dir::DirEntry;

  use super::*;

  #[test]
  fn embeds_the_entry_point_and_session_helper() {
    assert!(EXTENSION.get_file("index.ts").is_some());
    assert!(EXTENSION.get_file("sessions.mjs").is_some());
  }

  #[test]
  fn installs_once_and_removes_old_versions() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    let acp = home.path().join("pi").join("acp");
    fs::create_dir_all(acp.join("extension-old"))?;

    let first = install(&acp)?;
    assert!(first.join("index.ts").is_file());
    assert!(!acp.join("extension-old").exists());

    fs::write(first.join("marker"), "")?;
    assert_eq!(install(&acp)?, first);
    assert!(
      first.join("marker").exists(),
      "an installed version is kept"
    );
    Ok(())
  }

  #[test]
  fn rejects_unsafe_paths() -> anyhow::Result<()> {
    static ENTRIES: [DirEntry<'static>; 1] = [DirEntry::File(File::new("../evil.ts", b""))];
    let home = tempfile::tempdir()?;
    assert!(install_dir(&Dir::new("", &ENTRIES), home.path()).is_err());
    assert!(fs::read_dir(home.path())?.next().is_none());
    Ok(())
  }
}
