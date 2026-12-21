//! Reads installed npm packages (`<node_dir>/lib/node_modules/<package>`).

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use serde_json::Value;

use crate::platform::nodejs;

/// Resolves the `bin` entry for `name` from the installed package's `package.json`.
///
/// Follows npm's own rules: `bin` as a string is the binary named after the
/// package, `bin` as an object is keyed by binary name (then by the unscoped name,
/// then the only entry), and the path is resolved relative to the package
/// directory. A path that escapes the package directory is rejected.
pub fn resolve_bin(
  node_dir: &Path,
  name: &str,
) -> anyhow::Result<PathBuf> {
  let mut dir = nodejs::modules_dir(node_dir);
  dir.extend(name.split('/'));
  let path = dir.join("package.json");
  let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
  let package: Value =
    serde_json::from_slice(&data).with_context(|| format!("read {}", path.display()))?;

  let bin = package.get("bin");
  let entry = match bin {
    Some(Value::String(entry)) => Some(entry.as_str()),
    Some(Value::Object(bins)) => bins
      .get(name)
      .or_else(|| bins.get(name.rsplit('/').next().unwrap_or_default()))
      .and_then(Value::as_str)
      .or_else(|| match bins.len() {
        1 => bins.values().next().and_then(Value::as_str),
        _ => None,
      }),
    Some(_) | None => None,
  };
  let Some(entry) = entry else {
    anyhow::bail!("no `bin` for {name} in {}", path.display());
  };

  let relative = Path::new(entry);
  if relative.is_absolute()
    || relative
      .components()
      .any(|c| matches!(c, std::path::Component::ParentDir))
  {
    anyhow::bail!("bin {entry:?} for {name} escapes {}", dir.display());
  }
  Ok(dir.join(relative))
}

#[cfg(test)]
mod tests {
  use std::fs;

  use super::resolve_bin;

  fn write_package(
    root: &std::path::Path,
    dir: &str,
    json: &str,
  ) -> anyhow::Result<std::path::PathBuf> {
    let node_dir = root.join("nodejs");
    let package = crate::platform::nodejs::modules_dir(&node_dir).join(dir);
    fs::create_dir_all(&package)?;
    fs::write(package.join("package.json"), json)?;
    Ok(node_dir)
  }

  #[test]
  fn resolves_the_only_entry_when_the_name_differs() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let node_dir = write_package(
      root.path(),
      "@earendil-works/pi-coding-agent",
      r#"{"bin": {"pi": "dist/cli.js"}}"#,
    )?;
    let bin = resolve_bin(&node_dir, "@earendil-works/pi-coding-agent")?;
    assert!(bin.ends_with("cli.js"), "{bin:?}");
    Ok(())
  }

  #[test]
  fn resolves_object_bin() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let node_dir = write_package(
      root.path(),
      "chrome-devtools-mcp",
      r#"{"bin": {"chrome-devtools-mcp": "./out/cli.js"}}"#,
    )?;
    let bin = resolve_bin(&node_dir, "chrome-devtools-mcp")?;
    assert!(bin.ends_with("chrome-devtools-mcp/out/cli.js"), "{bin:?}");
    Ok(())
  }

  #[test]
  fn resolves_string_bin_for_the_package_name() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let node_dir = write_package(root.path(), "tool", r#"{"bin": "./cli.js"}"#)?;
    let bin = resolve_bin(&node_dir, "tool")?;
    assert!(bin.ends_with("tool/cli.js"), "{bin:?}");
    Ok(())
  }

  #[test]
  fn resolves_scoped_package() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let node_dir = write_package(root.path(), "@scope/tool", r#"{"bin": {"tool": "bin.js"}}"#)?;
    let bin = resolve_bin(&node_dir, "@scope/tool")?;
    assert!(bin.ends_with("@scope/tool/bin.js"), "{bin:?}");
    assert!(resolve_bin(&node_dir, "@scope/tool-denied").is_err());
    Ok(())
  }

  #[test]
  fn rejects_missing_and_escaping_bins() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let node_dir = write_package(root.path(), "tool", r#"{"bin": {"tool": "../escape.js"}}"#)?;
    assert!(resolve_bin(&node_dir, "tool").is_err());

    let node_dir = write_package(root.path(), "empty", "{}")?;
    assert!(resolve_bin(&node_dir, "empty").is_err());
    Ok(())
  }
}
