# Install

Download the executable for your platform from the [latest release](https://github.com/alshlabs/portobello/releases/latest) and put it on your `PATH`. I normally do so under `$HOME/.local/portobello`, with the harnesses' files in a `home` folder next to it.

Releases are built for Linux (AMD64, ARM64), MacOS (Apple Silicon) and Windows (AMD64, ARM64).

```bash
# Linux and MacOS: run the line for your platform

# Linux AMD64
mkdir -p "$HOME/.local/portobello" && \
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-linux-amd64.tar.gz | tar -xvzf - -C "$HOME/.local/portobello"

# Linux ARM64
mkdir -p "$HOME/.local/portobello" && \
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-linux-arm64.tar.gz | tar -xvzf - -C "$HOME/.local/portobello"

# MacOS ARM64 (Apple Silicon)
mkdir -p "$HOME/.local/portobello" && \
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-macos-arm64.tar.gz | tar -xvzf - -C "$HOME/.local/portobello"

# Add these lines to your ~/.bashrc or ~/.zshrc
export PORTOBELLO_HOME="$HOME/.local/portobello/home"
export PATH="$HOME/.local/portobello:$PATH"

# Optional: call the harnesses by name
ln -s "$HOME/.local/portobello/portobello" "$HOME/.local/portobello/pi"
ln -s "$HOME/.local/portobello/portobello" "$HOME/.local/portobello/dsh"
ln -s "$HOME/.local/portobello/portobello" "$HOME/.local/portobello/orca"   # Linux only
ln -s "$HOME/.local/portobello/portobello" "$HOME/.local/portobello/claude"
ln -s "$HOME/.local/portobello/portobello" "$HOME/.local/portobello/opencode"
ln -s "$HOME/.local/portobello/portobello" "$HOME/.local/portobello/lightpanda"

# Run it
pi
dsh web
```

The Linux binaries are static (musl), but the Node.js and the native harnesses they download are glibc builds, so pi, dsh, Claude Code and opencode won't run on musl distributions such as Alpine.

## Windows

```powershell
# Windows (modern windows comes with "curl" and "tar")
$dir = "$HOME\.local\portobello"
New-Item -ItemType Directory -Force $dir | Out-Null

# Windows AMD64
curl.exe -L -o "$env:TEMP\portobello.tar.gz" https://github.com/alshlabs/portobello/releases/latest/download/portobello-windows-amd64.tar.gz

# Windows ARM64
curl.exe -L -o "$env:TEMP\portobello.tar.gz" https://github.com/alshlabs/portobello/releases/latest/download/portobello-windows-arm64.tar.gz

tar -xvzf "$env:TEMP\portobello.tar.gz" -C $dir
Remove-Item "$env:TEMP\portobello.tar.gz"

# Optional: call the harnesses by name
Set-Content "$dir\pi.cmd" "@portobello pi %*"
Set-Content "$dir\dsh.cmd" "@portobello dsh %*"
Set-Content "$dir\claude.cmd" "@portobello claude %*"
Set-Content "$dir\opencode.cmd" "@portobello opencode %*"

# Set PORTOBELLO_HOME and add the folder to your PATH (for this terminal, and for new terminals)
$env:PORTOBELLO_HOME = "$dir\home"
[Environment]::SetEnvironmentVariable("PORTOBELLO_HOME", "$dir\home", "User")
$env:Path += ";$dir"
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (";$userPath;" -notlike "*;$dir;*") { [Environment]::SetEnvironmentVariable("Path", "$userPath;$dir", "User") }

# Run it
pi
dsh web
```

## Uninstall

Everything is installed in `$HOME/.local/portobello` (other than each harness's user config).

To uninstall, delete the folder and remove it and `PORTOBELLO_HOME` from your shell profile or environment. Orca's shared browser pairing is kept per user in `~/.config/portobello`; delete that too.

```bash
# Linux and MacOS
rm -rf "$HOME/.local/portobello"

# Windows (PowerShell)
Remove-Item -Recurse -Force "$HOME\.local\portobello"
```

## Multi-User

You may have several users on your system and want them all to share the same harness installs.

```bash
# Linux AMD64 (use portobello-linux-arm64 or portobello-macos-arm64 for other platforms)
sudo mkdir -p "/usr/local/portobello" "/usr/local/bin" && \
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-linux-amd64.tar.gz | sudo tar -xvzf - -C "/usr/local/portobello" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/portobello" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/pi" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/dsh" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/claude" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/opencode" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/lightpanda"

# Every user needs the same PORTOBELLO_HOME, e.g. in /etc/environment or /etc/profile.d/portobello.sh
export PORTOBELLO_HOME="/usr/local/portobello/home"

# Install the harnesses (the first start must run as root, as users can't write there)
sudo --preserve-env=PORTOBELLO_HOME pi exec --version
sudo --preserve-env=PORTOBELLO_HOME dsh --version
sudo --preserve-env=PORTOBELLO_HOME claude --version
sudo --preserve-env=PORTOBELLO_HOME opencode --version

# Run it (any user)
pi
dsh web

# Upgrade (as root)
sudo portobello update
# or only portobello itself
sudo portobello update --self
```

## Development

```bash
cargo build
cargo test
cargo xfmt --check                                      # formatting (cargo install cargo-xfmt)
cargo clippy --all-targets --workspace -- -D warnings   # lints, as run in CI
```

Every push to `main` is built for all platforms and published as a GitHub release by `.github/workflows/release.yaml`.

Each command lives in `src/cmd/<name>`. Logic shared between commands (downloading and installing Node.js, versioned binary installs, archives, HTTP, process exec, the home folder) lives in `src/platform/<name>`. See `AGENTS.md` for the conventions.
