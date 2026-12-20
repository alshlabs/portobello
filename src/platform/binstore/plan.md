# Plan: `platform::binstore`

This is shared storage for tools that ship as one self-contained binary.
`claude` and `opencode` use it. It handles:

- version directories
- channel pointer files
- the sticky default channel
- verified downloads
- garbage collection

Each command supplies only a small resolver, which says which version a
channel points to and where to download it.

## On-disk layout

```
<PORTOBELLO_HOME>/<cmd>/
  versions/<version>/<bin>[.exe]    # never modified after install
  channels/<channel>                # contains a version, e.g. "2.6.6"
  default                           # sticky channel; only used by multi-channel tools
```

- `<bin>` is a fixed name chosen by the command (`claude`, `opencode`). Whatever
  the upstream file or archive entry is called, it is renamed to this.
- Versions are shared between channels, so a version that two channels point
  to is downloaded once.
- A version directory is complete or absent. It is built in a temp directory
  next to `versions/` and renamed into place. A running binary is therefore
  never touched, which matters on Windows, where a running `.exe` can't be
  replaced.

## API sketch

```rust
pub enum Format {
  Raw,   // the download is the binary (claude)
  TarGz, // the binary is an entry in a .tar.gz (opencode, Linux)
  Zip,   // the binary is an entry in a .zip (opencode, macOS and Windows)
}

pub struct Release {
  pub version: String,     // validated against ^\d+\.\d+\.\d+
  pub url: String,
  pub sha256: String,      // lowercase hex of the downloaded file
  pub size: Option<u64>,   // checked when known
  pub format: Format,
}

pub struct Store { /* root: <PORTOBELLO_HOME>/<cmd>, bin: file name */ }

impl Store {
  pub fn new(cmd: &str, bin: &str) -> anyhow::Result<Self>;
  pub fn binary(&self, version: &str) -> PathBuf;
  pub fn channel_version(&self, channel: &str) -> anyhow::Result<Option<String>>;
  pub fn installed_channels(&self) -> anyhow::Result<Vec<String>>;
  pub fn default_channel(&self) -> anyhow::Result<Option<String>>;
  pub fn set_default_channel(&self, channel: &str) -> anyhow::Result<()>;

  /// Downloads `release` if needed and points `channel` at it.
  /// Returns the previous version, so callers can print "a → b".
  pub fn install(&self, channel: &str, release: &Release, force: bool)
    -> anyhow::Result<Option<String>>;

  /// Removes versions that no channel references. Errors are ignored.
  pub fn gc(&self);
}
```

- Resolving a channel into a `Release` stays in each command, because the
  release sources share nothing.
- Each command also owns its own "is it installed, otherwise install it, then
  exec" logic and its own argument parsing. The store only provides the parts
  those are built from.

## Install steps

1. If `versions/<v>/<bin>` exists and `force` is off, skip to step 5.
2. Stream `url` into a temp file inside `<cmd>/`, using `platform::http::get`
   and `io::copy` through a SHA-256 writer (`sha2`).
   - Never buffer the download in memory; files are 130–300 MB.
   - Check the size (when known) and the SHA-256. On a mismatch, delete the
     temp file and return an error that names the URL.
3. Into a temp directory inside `versions/`:
   - `Raw`: move the downloaded file in as `<bin>`.
   - `TarGz` and `Zip`: extract only the entry whose file name is `<bin>` or
     `<bin>.exe`, at any depth. It's an error if there is no such entry.
   - Set mode `0o755` on Unix.
4. Rename the temp directory to `versions/<v>`.
   - With `force`, first rename the old directory out of the way; GC deletes it
     later.
   - If another process won the race and `versions/<v>` already exists, use
     theirs.
5. Write `channels/<channel>` through a temp file and a rename.
6. Run `gc()`.

## Archive helpers

`platform::archive::extract_tar_gz` and `extract_zip` always strip the
top-level folder, which suits the Node.js archives. opencode's tarball has
`opencode` at the root, so those helpers would skip it.

Add `extract_tar_gz_file(reader, name, dest)` and
`extract_zip_file(reader, name, dest)`. Each writes the single matching entry
to `dest` and errors if it's missing. Zip needs `Seek`; the download already
sits in a temp file, so that's free.

## Target detection: `platform::target`

This is a new module, used by both resolvers.

- `os()` and `arch()` come from `cfg!(target_os)` and `cfg!(target_arch)`.
- `is_musl()` is Linux only. It returns true when portobello itself was built
  for the musl target. Checking for `/lib/libc.musl-*.so.1` on disk is not
  enough: `musl-tools` on a glibc distro leaves the loader behind, and the
  downloaded musl binaries then fail to exec.
- `has_avx2()` is x86_64 only. It uses
  `std::arch::is_x86_feature_detected!("avx2")`.
  - This is a std macro, so no dependency is needed, and it works the same on
    every OS. That's simpler than parsing `/proc/cpuinfo` or calling `sysctl`.
  - Under Rosetta it reports no AVX2, so an x64 portobello on Apple Silicon
    correctly picks a baseline build.
  - On any other architecture it returns `false`.

## Testing

Unit tests, against a temp directory:

- Channel files and the default file round-trip.
- GC keeps referenced versions and removes the rest.
- Install skips a version that's already present unless `force` is set.
- A checksum mismatch is rejected and leaves no partial version directory.
  Test this with a local file and a fake `Release`.
- The single-entry tar.gz and zip extractors work at the root and at depth.
  Build the archives in the test.
