use std::fs;
use std::io;
use std::io::Read;
use std::io::Seek;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use flate2::read::GzDecoder;
use tar::EntryType;

/// Extracts a .tar.gz into dest, dropping the archive's top-level folder
/// (like `tar --strip-components=1`).
pub fn extract_tar_gz(
  reader: impl Read,
  dest: &Path,
) -> anyhow::Result<()> {
  let mut archive = tar::Archive::new(GzDecoder::new(reader));

  for entry in archive.entries()? {
    let mut entry = entry?;
    let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
    let Some(target) = strip_target(dest, &name)? else {
      continue;
    };

    match entry.header().entry_type() {
      EntryType::Directory => fs::create_dir_all(&target)?,
      EntryType::Regular | EntryType::Continuous => {
        let mode = entry.header().mode()?;
        write_file(&target, &mut entry, mode)?;
      }
      EntryType::Symlink => {
        create_parent(&target)?;
        entry.unpack(&target)?;
      }
      EntryType::Link => {
        let Some(link_name) = entry.link_name_bytes() else {
          anyhow::bail!("archive hard link without a target: {name}");
        };
        let link_name = String::from_utf8_lossy(&link_name).into_owned();
        if let Some(source) = strip_target(dest, &link_name)? {
          create_parent(&target)?;
          fs::hard_link(&source, &target)?;
        }
      }
      _ => {}
    }
  }

  Ok(())
}

/// Extracts a .zip into dest, dropping the archive's top-level folder.
pub fn extract_zip(
  reader: impl Read + Seek,
  dest: &Path,
) -> anyhow::Result<()> {
  let mut archive = zip::ZipArchive::new(reader)?;

  for i in 0..archive.len() {
    let mut file = archive.by_index(i)?;
    let name = file.name()?.into_owned();
    let Some(target) = strip_target(dest, &name)? else {
      continue;
    };
    if file.is_dir() {
      fs::create_dir_all(&target)?;
      continue;
    }
    let mode = file.unix_mode().unwrap_or(0o644);
    write_file(&target, &mut file, mode)?;
  }

  Ok(())
}

/// Drops the first path component of an archive entry and joins the rest onto
/// dest. Returns `None` for the top-level folder itself. Entries that would land
/// outside dest are rejected.
fn strip_target(
  dest: &Path,
  name: &str,
) -> anyhow::Result<Option<PathBuf>> {
  let trimmed = name.strip_prefix("./").unwrap_or(name);
  let Some((_, rest)) = trimmed.split_once('/') else {
    return Ok(None);
  };

  let mut target = dest.to_path_buf();
  let mut empty = true;
  for part in rest.split('/') {
    if part.is_empty() || part == "." {
      continue;
    }
    // Each part must be exactly one plain name: no "..", roots, drive letters, etc
    let mut components = Path::new(part).components();
    match (components.next(), components.next()) {
      (Some(Component::Normal(part)), None) => target.push(part),
      _ => anyhow::bail!("archive entry outside destination: {name}"),
    }
    empty = false;
  }

  Ok((!empty).then_some(target))
}

fn create_parent(path: &Path) -> anyhow::Result<()> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  Ok(())
}

fn write_file(
  path: &Path,
  reader: &mut impl Read,
  mode: u32,
) -> anyhow::Result<()> {
  create_parent(path)?;

  let mut options = fs::OpenOptions::new();
  options.write(true).create(true).truncate(true);
  #[cfg(unix)]
  {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(mode & 0o777);
  }
  #[cfg(not(unix))]
  let _ = mode;

  let mut file = options
    .open(path)
    .with_context(|| format!("create {}", path.display()))?;
  io::copy(reader, &mut file)?;
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn strip(name: &str) -> anyhow::Result<Option<PathBuf>> {
    strip_target(Path::new("dest"), name)
  }

  #[test]
  fn strips_the_top_level_folder() -> anyhow::Result<()> {
    assert_eq!(
      strip("node-v1/bin/node")?,
      Some(Path::new("dest").join("bin").join("node"))
    );
    assert_eq!(
      strip("./node-v1/bin/node")?,
      Some(Path::new("dest").join("bin").join("node"))
    );
    assert_eq!(strip("node-v1/lib/")?, Some(Path::new("dest").join("lib")));
    Ok(())
  }

  #[test]
  fn skips_the_top_level_folder_itself() -> anyhow::Result<()> {
    assert_eq!(strip("node-v1")?, None);
    assert_eq!(strip("node-v1/")?, None);
    assert_eq!(strip("node-v1/./")?, None);
    Ok(())
  }

  #[test]
  fn rejects_entries_outside_dest() {
    assert!(strip("node-v1/../etc/passwd").is_err());
    assert!(strip("node-v1/lib/../../x").is_err());
  }
}
