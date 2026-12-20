# Plan: `portobello opencode`

opencode ships as a single self-contained binary of about 130 MB compressed.
Portobello downloads it from GitHub releases, verifies it, keeps it up to date,
and runs it with every argument passed through.

Storage, verification and GC come from `platform::binstore` (see
`src/platform/binstore/plan.md`). This plan covers only what is specific to
opencode.

## Release source: GitHub

Repo: `anomalyco/opencode`. It was renamed from `sst/opencode`; GitHub
redirects the old name, but we use the new one.

| Purpose        | URL                                                                              |
| -------------- | -------------------------------------------------------------------------------- |
| Latest version | `https://api.github.com/repos/anomalyco/opencode/releases?per_page=30`           |
| Checksums      | `https://github.com/anomalyco/opencode/releases/download/v{v}/SHA256SUMS`        |
| Archive        | `https://github.com/anomalyco/opencode/releases/download/v{v}/opencode-{target}.{ext}` |

### Finding the latest version

Don't use `releases/latest`. The repo also publishes unrelated releases, such
as `process-daemon-v0.6.1` and `cli-rs-v0.1.0-preview.*`, and one of those
could become GitHub's "latest".

Instead:

1. List the releases and keep the ones that are not a draft, not a prerelease,
   and have a tag matching `^v\d+\.\d+\.\d+$`.
2. Take the highest by semver, using the existing `semver` dependency.
3. If none match, return an error rather than guess.

The API needs a `User-Agent`, which `platform::http::get` already sends.

Unauthenticated, the API allows 60 requests per hour per IP. It is only called
on first install and on `update`, never on a normal launch, so that's fine. If
we hit the limit, report GitHub's error clearly. Sending `GITHUB_TOKEN` is out
of scope for v1.

### Checksums

`SHA256SUMS` is plain text, one `<sha256>  <asset name>` line per asset (for
example `bb74…253d  opencode-darwin-arm64.zip`).

- Download it, find the line for our asset, and pass the hash to
  `binstore::Release`.
- If our asset isn't listed, return an error.
- The download links themselves don't use the API, so they don't count toward
  the rate limit.

### Assets and target mapping

| Build target   | Asset                                                        | Format |
| -------------- | ------------------------------------------------------------ | ------ |
| linux x86_64   | `opencode-linux-x64[-baseline][-musl].tar.gz`                | TarGz  |
| linux aarch64  | `opencode-linux-arm64[-musl].tar.gz`                         | TarGz  |
| macos x86_64   | `opencode-darwin-x64[-baseline].zip`                         | Zip    |
| macos aarch64  | `opencode-darwin-arm64.zip`                                  | Zip    |
| windows x86_64 | `opencode-windows-x64[-baseline].zip`                        | Zip    |
| windows arm64  | `opencode-windows-arm64.zip`                                 | Zip    |

- Add `-baseline` on x86_64 when `platform::target::has_avx2()` is false.
- Add `-musl` on Linux when `platform::target::is_musl()` is true. The order is
  `-baseline-musl`, which matches the asset names and their install script.
- An unsupported target is an error.
- Each archive contains only the binary. The Linux tarball has `opencode` at
  its root. The binary is extracted by name (`opencode` or `opencode.exe`) at
  any depth, so layout differences between the zip and the tarball don't
  matter.
- The `opencode-desktop-*` assets are the desktop app and are ignored.

## On-disk layout

```
<PORTOBELLO_HOME>/opencode/
  versions/<version>/opencode[.exe]
  channels/latest
```

- There is one channel, `latest`, which tracks stable GitHub releases. There is
  no `--channel` flag and no `default` file. The store still uses
  `channels/latest`, so adding channels later wouldn't need a migration.
- opencode's config and data stay where opencode normally keeps them
  (`~/.config/opencode` and `~/.local/share/opencode`). We don't override
  `XDG_*` or any `OPENCODE_*` paths, which is consistent with `claude` and
  `pi`.

## Commands

### `portobello opencode [args...]`

Also available through an `opencode` symlink, using the existing argv[0]
dispatch.

1. If `channels/latest` is missing, or the version it names isn't on disk,
   install it.
2. Exec `versions/<v>/opencode` with the args, using `platform::exec`.
   - Set `OPENCODE_DISABLE_AUTOUPDATE=1`. Otherwise opencode updates itself
     outside `PORTOBELLO_HOME`. The flag is checked in
     `packages/cli/src/services/updater.ts`.
   - Like `PiCommand`, the clap struct disables the help and version flags, so
     `--help` and `--version` reach opencode.

### `portobello opencode update [--force]`

- Resolve the latest version and install it with `binstore`.
- Print `opencode: 2.6.5 → 2.6.6` or `opencode: 2.6.6 (up to date)`.
- If the version changed, add "Restart any running opencode sessions to use
  the new version."
- Pinning a version (`update 2.6.0`) is not in v1.
- opencode releases often (six releases between 17 and 20 December 2026), so
  GC after each install matters.

### opencode's own `upgrade` subcommand

opencode has `opencode upgrade [target]`, which reinstalls through whichever
install method it detects. Run directly, it would write outside portobello.

- Intercept `upgrade` the same way we intercept `update`, and route it to
  portobello's updater.
- If a target version is given, return an error saying pinning isn't
  supported.
- During implementation, confirm the exact subcommand name in the version we
  ship.

As of 2.6.6, opencode lists `update` as an alias of `upgrade`, so
intercepting both hides nothing that would have worked inside portobello. The
only side effect is that `portobello opencode update` can't be used to open a
project directory literally named `update`. In that case, use `./update`.

## Code layout

```
src/cmd/opencode/
  mod.rs
  main.rs              # OpencodeCommand: intercept update/upgrade, ensure installed, exec
  release.rs           # GitHub release lookup, SHA256SUMS parsing, asset name mapping
  cmd/update/main.rs   # update subcommand
```

This replaces the current stub, which bails with "opencode is not implemented
yet".

## Things we accept

- opencode may still show an "update available" notice. Check during
  implementation whether `OPENCODE_DISABLE_AUTOUPDATE` hides it too. To test,
  install an older version by editing `channels/latest`.
- The baseline build is chosen automatically and can't be overridden in v1.

## Testing

Unit tests:

- Asset name mapping for every row in the table, including `-baseline-musl`.
- `SHA256SUMS` parsing: finds our asset, errors when it's missing, and ignores
  blank lines.
- Release filtering: skips drafts, prereleases and non-`v` tags such as
  `process-daemon-v0.6.1`, and picks the highest semver rather than the first
  in the list. Test against a fixture JSON.

Manual tests on the host:

- First-run install.
- `update` when up to date, and with `--force`.
- `upgrade` being intercepted.
- A tampered checksum is rejected.

No local cross-compiling. CI covers the other targets.
