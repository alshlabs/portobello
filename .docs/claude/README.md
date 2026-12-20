# Claude Code

[Claude Code](https://github.com/anthropics/claude-code), from Anthropic's release channels, as a native binary.

Claude Code would normally update itself, installing new versions outside `$PORTOBELLO_HOME`. Portobello turns its auto-updater off (`DISABLE_AUTOUPDATER=1`) and handles `update` and `upgrade` itself. Every other argument goes to the harness.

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

```bash
portobello claude -p "task"
```

## How installs work

Claude Code ships as a single native binary. Portobello downloads the build for your platform, checks it against the publisher's SHA-256, and installs it into a new `versions/<version>` folder before switching to it, so a failed download leaves the working version alone.

```text
$PORTOBELLO_HOME/claude/
├── versions/<version>/claude
├── channels/              # latest, stable: the version each channel points to
└── default                # the channel used when none is given
```

Versions no longer used by any channel are removed.

To start from scratch, delete `$PORTOBELLO_HOME/claude`. It's reinstalled the next time you run it.
