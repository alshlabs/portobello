# Portobello 🍄‍🟫

Portable installs of AI coding tools, from a single binary.

- One native executable for every harness, which upgrades itself.
- Native harnesses are downloaded straight from their publishers, checksum-verified, and kept out of your global install folders.
- Each harness gets its own Node.js when it needs one, so `nvm`, `fnm` or a broken `corepack` can't take it away.
- Everything lives in one folder. Delete it to uninstall.

## Install

_**MacOS Users**: MacOS uses ancient CLI utils. You need to manually update them to the modern GNU coreutils. Get modern ones via [brew](https://formulae.brew.sh/formula/coreutils) or use [uutils/coreutils](https://github.com/uutils/coreutils)._

_**Windows Users**: I recommend installing [MSYS2](https://www.msys2.org/), installing zsh, omzsh and [uutils/coreutils](https://github.com/uutils/coreutils). WSL2 is also alright if you're happy with the VM workflow that comes with it._

```bash
mkdir -p "$HOME/.local/portobello"

# Linux AMD64
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-linux-amd64.tar.gz | tar -xvzf - -C "$HOME/.local/portobello"

# Linux ARM64
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-linux-arm64.tar.gz | tar -xvzf - -C "$HOME/.local/portobello"

# MacOS ARM64
curl -L --url https://github.com/alshlabs/portobello/releases/latest/download/portobello-macos-arm64.tar.gz | tar -xvzf - -C "$HOME/.local/portobello"

# If not already, add local/bin to PATH
export PATH="$HOME/.local/bin:$PATH"

# Link portobello there
ln -sr "$HOME/.local/portobello/portobello" "$HOME/.local/bin/portobello"

# Link the tools you use by name
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/pi"
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/dsh"
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/opencode"
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/claude"
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/lightpanda"
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/chrome-devtools-mcp"
ln -sr "$HOME/.local/bin/portobello" "$HOME/.local/bin/bento"

# Then call them directly
pi
dsh
opencode
claude
lightpanda
chrome-devtools-mcp
bento
```

## Update and Uninstall

```bash
# Update every installed harness, then portobello itself
portobello update

# Update only portobello itself
portobello update --self

# Reinstall even when already up to date
portobello update --force

# Uninstall
rm -rf "$HOME/.local/portobello" "$HOME/.local/bin/portobello"
```

`update` only touches harnesses that are already installed in `$PORTOBELLO_HOME`. `upgrade`, `up` and `u` are aliases. Each harness keeps its own update command (`pi update`, `dsh portable update`, `claude update`, `opencode update`, `lightpanda update`, `chrome-devtools-mcp update`, `orca update`) for updating one of them.

Windows, multi-user and uninstall: [`.docs/install`](.docs/install/README.md).

## Harnesses

| Command    | Harness                                                               | Bundled tools       | Docs                             |
| ---------- | --------------------------------------------------------------------- | ------------------- | -------------------------------- |
| `pi`       | [Pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent)    | Node.js, npm        | [`.docs/pi`](.docs/pi/README.md) |
| `dsh`      | [DeepSeek Harness](https://www.npmjs.com/package/@deepseek-ai/dsh)     | Node.js, npm, pnpm  | [`.docs/dsh`](.docs/dsh/README.md) |
| `claude`   | [Claude Code](https://github.com/anthropics/claude-code)               | none (native)       | [`.docs/claude`](.docs/claude/README.md) |
| `opencode` | [opencode](https://github.com/anomalyco/opencode)                      | none (native)       | [`.docs/opencode`](.docs/opencode/README.md) |
| `lightpanda` | [Lightpanda](https://github.com/lightpanda-io/browser) headless browser (**Linux and macOS only**) | none (native) | [`.docs/lightpanda`](.docs/lightpanda/README.md) |
| `chrome-devtools-mcp` | [chrome-devtools-mcp](https://www.npmjs.com/package/chrome-devtools-mcp) | Node.js, npm | [`.docs/chrome-devtools-mcp`](.docs/chrome-devtools-mcp/README.md) |
| `orca`     | [Orca](https://github.com/stablyai/orca) headless server (**Linux only**) | Orca's AppImage | [`.docs/orca`](.docs/orca/README.md) |
| `bento`    | Terminal interface for ACP harnesses (`bento tui`)                     | none                | [Bento](#bento)                  |

## Bento

`bento tui` is a minimal readline/printline terminal for an ACP harness. Its default harness is `pi acp`; lines read from stdin are sent as prompts, agent text is printed, and tool permission requests are answered on stdin (`y` allows once, `a` always, anything else rejects).

```bash
bento tui                                  # chat with `pi acp` in the current folder
bento tui --harness "opencode acp"         # any ACP harness: the command is split on spaces
```

`--theme minimal` is the only theme and the default. One harness and one session run per terminal.
