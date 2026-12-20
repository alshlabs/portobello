# Portobello 🍄‍🟫

Portable installs of AI tools, from a single binary.

```bash
# Call the tool
./portobello pi

# Link the tool as `pi`
ln -sr ./portobello ./pi

# Call it directly as pi
./pi
```

- Native harnesses (Claude Code, opencode) are downloaded straight from their publishers, checksum-verified, and kept out of your global install folders.
- One native executable for every harness, which upgrades itself.
- Everything lives in one folder. Delete it to uninstall.

| Command          | Harness                                                  | Bundled tools        |
| ---------------- | -------------------------------------------------------- | -------------------- |
| `pi`  | [Pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) (`@earendil-works/pi-coding-agent`) | Node.js, npm         |
| `dsh` | [DeepSeek Harness](https://www.npmjs.com/package/@deepseek-ai/dsh) (`@deepseek-ai/dsh`) | Node.js, npm, pnpm   |
| `claude` | [Claude Code](https://github.com/anthropics/claude-code), from Anthropic's release channels | none (native binary) |
| `opencode` | [opencode](https://github.com/anomalyco/opencode), from its GitHub releases | none (native binary) |
| `orca` | [Orca](https://github.com/stablyai/orca), as a headless server with its web client (**Linux only**) | Orca's own AppImage |

## How This Works and Why

`portobello` is a single native executable. It wraps and manages the process that runs each harness.

The first time you run a Node.js harness (pi, dsh), Portobello downloads the latest Node.js LTS from [nodejs.org](https://nodejs.org) into that harness's own folder, then installs the harness from npm into it. Setup output goes to stderr, so the first start is safe even when an editor launches the harness and reads its stdout (for example `dsh acp`).

```text
$PORTOBELLO_HOME/
├── pi/
│   ├── nodejs/             # Node.js + pi
│   └── acp/extension-<hash>/   # the pi extension `pi acp` loads
├── dsh/
│   ├── nodejs/             # Node.js + dsh + pnpm
│   ├── npm-cache/
│   └── pnpm/               # pnpm store, cache, state and global dir
├── orca/
│   ├── current -> versions/<version>-<id>
│   └── versions/           # extracted Orca AppImages
├── claude/
│   ├── versions/<version>/claude
│   ├── channels/           # latest, stable: the version each channel points to
│   └── default             # the channel used when none is given
└── opencode/
    ├── versions/<version>/opencode
    └── channels/latest
```

Orca is different: it is an Electron app, so Portobello downloads its official Linux AppImage instead (see [Orca](#orca)).

Claude Code and opencode ship as single native binaries, so there is no Node.js. Portobello downloads the build for your platform, checks it against the publisher's SHA-256, and installs it into a new `versions/<version>` folder before switching to it, so a failed download leaves the working version alone. Versions no longer used by any channel are removed. See [Claude Code and opencode](#claude-code-and-opencode).

The home folder is `$PORTOBELLO_HOME`. When that isn't set, it's `.portobello` in the **current directory**, so you will usually want to set `PORTOBELLO_HOME` (see [Install](#install)).

Your harness config stays where the harness normally keeps it (`~/.pi`, `~/.dsh`, `~/.config/orca`, `~/.claude`, `~/.config/opencode`, ...). Portobello doesn't touch it.

### But why?

You normally install these harnesses with `npm install -g`. The issue is, your `node` version may be managed by `n`/`nvm`/`fnm`.

- If you change your `node` version, the harness might disappear.
- `dsh` needs a working `pnpm` on your `PATH`, which a broken corepack or version manager setup can take away.
- You might end up with several copies of a harness in different global `node_modules`.
- You might have other dependencies rattling around in that global install folder.
- You might have several users sharing the same install (common with AI automation frameworks, where user permissions matter).

Portobello gives each harness its own dedicated `node` and keeps everything nice and deterministic.

## Usage

Every argument after the harness name is forwarded to the harness, except for pi, whose arguments go after `pi exec` (see [Pi](#pi)):

```bash
portobello pi                    # start pi
portobello pi exec -p "task"
portobello dsh web               # start dsh's web UI
portobello dsh headless "task"
portobello claude -p "task"
portobello opencode
```

### Calling a harness by name

If the executable is invoked as `pi`, `dsh`, `orca`, `claude` or `opencode` (via a symlink, or by renaming it), it behaves as that harness directly, so `pi ...` is the same as `portobello pi ...`:

```bash
ln -s "$(command -v portobello)" "$HOME/.local/bin/pi"
ln -s "$(command -v portobello)" "$HOME/.local/bin/dsh"
ln -s "$(command -v portobello)" "$HOME/.local/bin/claude"

pi
dsh web
claude
```

On Windows, where symlinks need extra permissions, use a small shim on your `PATH` instead, such as `pi.cmd` containing `@portobello pi %*`.

### Portable commands

dsh has a `portable` subcommand to reach its bundled tools (pi has them directly, see [Pi](#pi)):

```bash
dsh portable version             # show the installed and latest dsh versions
dsh portable update              # reinstall Node.js LTS, dsh and pnpm if npm has a newer dsh
dsh portable update --force      # reinstall even if dsh is up to date (e.g. to pick up a new Node.js LTS)
dsh portable update --check      # only check for a newer dsh (same as `dsh portable version`)
dsh portable node ...            # run dsh's bundled node
dsh portable npm ...             # run dsh's bundled npm
dsh portable pnpm ...            # run dsh's bundled pnpm
```

### Updating

```bash
pi update                        # pi's own updater, run with pi's bundled node/npm
dsh portable update              # see above (`dsh update` is passed to dsh itself)
orca update                      # install the latest Orca if it's newer (--force: always)
claude update                    # update every installed claude channel (--channel C: just one)
opencode update                  # update opencode to the newest stable release

# add --check to the dsh, orca, claude and opencode updates to only report whether one is available

portobello upgrade               # update portobello itself from GitHub releases
portobello upgrade --check       # check for a newer portobello without installing it
```

`portobello upgrade` also accepts `update`, `up` and `u`.

To start a harness from scratch, delete its folder (for example `$PORTOBELLO_HOME/pi`). It's reinstalled the next time you run it.

## Pi

Portobello's `pi` has its own subcommands. Pi's prompts and flags go after `pi exec`:

```bash
pi                               # start pi's TUI
pi exec [args...]                # run pi with every argument forwarded: pi exec --continue, pi exec -p "task"
pi node ...                      # run pi's bundled node
pi npm ...                       # run pi's bundled npm
pi update [args...]              # pi's own `pi update` (--extensions, --models, --all, ...), run with the bundled node/npm
pi acp                           # an ACP agent over stdio, for editors
```

Pi's own update check is turned off (`PI_SKIP_VERSION_CHECK=1`); use `pi update`.

### Editors (ACP)

`pi acp` lets editors that speak the [Agent Client Protocol](https://agentclientprotocol.com) use pi, without changes to your pi config. For example, in Zed's `settings.json`:

```json
{
  "agent_servers": {
    "pi": { "command": "pi", "args": ["acp"] }
  }
}
```

- Each editor session runs its own `pi --mode rpc` in the session's folder. Sessions are pi's normal sessions, so `pi exec --resume` lists them too. The editor can list, load, resume, fork, rename and delete them; deleting removes pi's session file and those of its subagents.
- Pi's own tools read and write files and run commands; the editor's file system and terminal aren't used.
- Modes: `ask` (default) asks before edits, commands and any other tool; `accept-edits` edits freely inside the session's folders and asks before the rest; `full` never asks. Reads and searches never ask.
- Additional folders from the editor are named to the model and count as inside for `accept-edits`. They are advisory: pi's tools can reach any path.
- The editor's MCP servers (stdio and HTTP) are added to the session, alongside those in your pi config. The model and thinking level can be picked from the editor.
- Dialogs of your other pi extensions show as forms in editors that support them, and are cancelled elsewhere.
- In editors that support subagents, the model can delegate to up to 4 running subagent sessions per session, one level deep. They show as child sessions, inherit the parent's mode and MCP servers, and are not listed by `session/list`.
- Log in once in a terminal (`pi`, then `/login`). Editors that support terminal login run `pi acp --login` for you.
- A small pi extension is installed into `$PORTOBELLO_HOME/pi/acp/extension-<hash>/` and loaded only by `pi acp`.

Not supported yet: forking from an earlier message, the editor's system prompt, plans, and the editor's file system and terminal.

## Claude Code and opencode

Claude Code and opencode would normally update themselves, installing new versions outside `$PORTOBELLO_HOME`. Portobello turns their auto-updaters off (`DISABLE_AUTOUPDATER=1`, `OPENCODE_DISABLE_AUTOUPDATE=1`) and handles `update` and `upgrade` itself. Every other argument goes to the harness.

### Claude Code

Claude Code has two release channels, `latest` and `stable`, and each can be installed side by side.

```bash
claude                           # run the default channel (latest, unless you've picked another)
claude --channel stable          # run stable, and make it the default from now on
claude --channel latest -p "hi"  # --channel must come first; everything after it goes to claude
claude update                    # update every installed channel
claude update --channel stable   # update (or install) just one channel
claude update --force            # download again even if up to date
claude update --check            # only report whether an update is available
```

The channel is chosen by, in order: `--channel`, then `$PORTOBELLO_CLAUDE_CHANNEL`, then the last `--channel` you used, then `latest`. The environment variable doesn't change the saved default.

### opencode

Portobello installs the newest stable opencode release from GitHub: the right build for your OS and CPU, including the `baseline` build on x64 CPUs without AVX2.

```bash
opencode                         # run opencode
opencode update                  # install the newest stable release (`upgrade` works too)
opencode update --force          # download again even if up to date
opencode update --check          # only report whether an update is available
```

Installing a specific version (`opencode upgrade <version>`) and `--method` aren't supported. Release checks use GitHub's unauthenticated API, which allows 60 requests an hour.

After an update, restart running sessions to use the new version. opencode keeps a background server running between sessions; the next `opencode` you start replaces it with the new version.

## Orca

`portobello orca` runs a headless [Orca](https://github.com/stablyai/orca) server on Linux, with its web client. It downloads and updates Orca for you, and pairs every browser automatically (no pairing links), so it can sit behind your own authentication (for example nginx with SSO). It fails on other platforms.

```bash
orca serve                       # serve Orca on http://127.0.0.1:6768 (installs Orca on first run)
orca serve --port 8080           # ...on http://127.0.0.1:8080
orca serve --address 0.0.0.0     # ...on port 6768 of every interface (no authentication!)
orca update                      # install the latest Orca if it's newer than the installed one
orca update --force              # ...even if it's up to date
orca update --check              # only check for a newer Orca (same as `orca version`)
orca version                     # show the installed and latest Orca versions
orca status                      # anything else goes to Orca's CLI, e.g. `orca pair devices`
```

Other `serve` options go to Orca (`--supervise`, `--json`, ...; see `orca serve --help`). `--bind`, `--pairing-address` and `--mobile-pairing` are refused, because Orca stays on loopback.

### Requirements

- Linux on x64 or arm64, with the libraries an Electron app needs
- `Xvfb` (e.g. `apt install xvfb`). Orca starts its own Xvfb when it uses its Electron server or renders browser panes.
- About 800 MB of disk per install, plus about 300 MB while downloading
- Optional: `setpriv` (util-linux, installed on most distributions), so Orca is stopped even if `portobello` is killed outright

### How installs work

On first run, Portobello downloads the latest Orca AppImage from GitHub, checks it against the sha512 in the release's `latest-linux.yml`, and extracts it (no FUSE needed) into `$PORTOBELLO_HOME/orca/versions/<version>-<id>`.

Every install goes into a new folder, and `current` is switched to it atomically, so a failed download or extraction leaves the working install alone. A server that is already running keeps using its own folder until you restart it. An old install is removed by a later `update` once no process is running from it.

### How `serve` works

```
browser ──▶ nginx (TLS + SSO) ──▶ portobello proxy ──▶ Orca
                                  127.0.0.1:6768       127.0.0.1:<random port>
```

1. Orca starts with `--bind 127.0.0.1` on a random free port, so it is never reachable from the network. As root, `--no-sandbox` is added, which Chromium needs to start.
2. Once Orca answers, the proxy pairs with it once, as a client, and saves that pairing in `~/.config/portobello/orca/pairing.json` (private to the user). Later starts reuse it. Every 5 minutes it checks that Orca still accepts the pairing, and pairs again if it doesn't (for example after a revoke).
3. The proxy on `<--address>:<--port>` (default `127.0.0.1:6768`) passes everything to Orca, including its WebSocket. The one change is to Orca's web client page (`/web-index.html`, also served as `/index.html`; `/` redirects there). The proxy adds a small script to it that hands the page that pairing, addressed to the host the browser used: `X-Forwarded-Host` (or `Host`) and `X-Forwarded-Proto`, giving `wss://` behind HTTPS. The script puts the pairing in the URL fragment, where the web client looks for one, so it never reaches a server log. It does nothing if the browser already saved a pairing for this Orca, or the URL already has one.
4. The browser saves the pairing, then registers a device key of its own, so each browser shows up once as its own "Web browser" device in `orca pair devices`.

Why not a cookie: Orca's web client has no cookie or header to inject. It authenticates inside an end-to-end encrypted WebSocket session, using a pairing code it reads from the page URL. And a pairing link from `orca pair` is single-use: the first browser that registers a key from it retires it. So the proxy exchanges a link for a lasting pairing (through `orca environment add`), which any number of browsers can share.

`serve` passes SIGINT, SIGTERM, SIGHUP and SIGQUIT on to Orca and exits with Orca's exit code. Messages from Portobello go to stderr, so `orca serve --json` still prints only Orca's JSON on stdout.

### Security

The proxy has no authentication of its own. Anything that can open a connection to it gets full access to Orca, including terminals running as the user `portobello` runs as. By default it only listens on `127.0.0.1`; with `--address` it listens where you say (and warns at startup if that isn't loopback). Behind the proxy, Orca's own checks on client addresses don't apply, because every connection reaches Orca from the proxy on loopback. So:

- **Put authentication in front of it for every path.** That includes the WebSocket upgrade on `/` and static assets, not just the page.
- **Every authenticated user is the same paired Orca device**, with full shell access. Your SSO policy decides who gets a shell on this machine.
- **Local users and processes on this machine** can reach `127.0.0.1` directly, without going through nginx.
- **The pairing ends up in browser storage.** To cut off one browser, find it in `orca pair devices` and run `orca pair revoke <id>`. To replace the shared pairing, revoke its device (the one in the `paired with Orca as device <id>` log line); the proxy pairs again within 5 minutes. Deleting `~/.config/portobello/orca/pairing.json` and restarting does the same at once.

### nginx

```nginx
map $http_upgrade $connection_upgrade {
  default upgrade;
  ''      close;
}

server {
  listen 443 ssl;
  server_name orca.example.com;
  # ssl_certificate ...;

  location / {
    # Your SSO here, covering this whole location, e.g.:
    # auth_request /oauth2/auth;
    # error_page 401 = /oauth2/sign_in;

    proxy_pass http://127.0.0.1:6768;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;
    proxy_read_timeout 1d;
    proxy_send_timeout 1d;
    proxy_buffering off;
  }
}
```

Serve it at the root of a host name. The web client connects to `wss://<host>/`, so a sub-path such as `/orca/` won't work.

### Running as a systemd service

```ini
# ~/.config/systemd/user/orca.service
[Unit]
Description=Orca headless server
After=network-online.target

[Service]
Environment=PORTOBELLO_HOME=%h/.local/portobello/home
ExecStart=%h/.local/portobello/portobello orca serve --supervise --port 6768
Restart=on-failure

[Install]
WantedBy=default.target
```

```bash
systemctl --user enable --now orca
loginctl enable-linger "$USER"          # keep it running after you log out

# Update: install the new version, then restart onto it
PORTOBELLO_HOME="$HOME/.local/portobello/home" portobello orca update && systemctl --user restart orca
```

Prefer this unit over `orca serve service install`. Orca's own service installer records the path of the versioned install, which a later update removes. It also skips the proxy.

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

# Run it
pi
dsh web
```

The Linux binaries are static (musl), but the Node.js and the native harnesses they download are glibc builds, so pi, dsh, Claude Code and opencode won't run on musl distributions such as Alpine.

# Install (Windows)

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

# Uninstall

Everything is installed in `$HOME/.local/portobello` (other than each harness's user config).

To uninstall, delete the folder and remove it and `PORTOBELLO_HOME` from your shell profile or environment. Orca's shared browser pairing is kept per user in `~/.config/portobello`; delete that too.

```bash
# Linux and MacOS
rm -rf "$HOME/.local/portobello"

# Windows (PowerShell)
Remove-Item -Recurse -Force "$HOME\.local\portobello"
```

# Install (Multi-User)

You may have several users on your system and want them all to share the same harness installs.

```bash
# Linux AMD64 (use portobello-linux-arm64 or portobello-macos-arm64 for other platforms)
sudo mkdir -p "/usr/local/portobello" "/usr/local/bin" && \
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-linux-amd64.tar.gz | sudo tar -xvzf - -C "/usr/local/portobello" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/portobello" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/pi" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/dsh" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/claude" && \
sudo ln -sf "/usr/local/portobello/portobello" "/usr/local/bin/opencode"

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
sudo portobello upgrade
sudo --preserve-env=PORTOBELLO_HOME dsh portable update
sudo --preserve-env=PORTOBELLO_HOME claude update
sudo --preserve-env=PORTOBELLO_HOME opencode update
```

# Development

```bash
cargo build
cargo test
cargo xfmt --check                                      # formatting (cargo install cargo-xfmt)
cargo clippy --all-targets --workspace -- -D warnings   # lints, as run in CI
```

Every push to `main` is built for all platforms and published as a GitHub release by `.github/workflows/release.yaml`.

Each command lives in `src/cmd/<name>`. Logic shared between commands (downloading and installing Node.js, versioned binary installs, archives, HTTP, process exec, the home folder) lives in `src/platform/<name>`. See `AGENTS.md` for the conventions.
