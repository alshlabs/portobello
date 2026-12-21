# Pi

[Pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) (`@earendil-works/pi-coding-agent`), bundled with its own Node.js and npm.

Portobello's `pi` intercepts its own subcommands and forwards every other argument to pi:

```bash
pi                               # start pi's TUI
pi [args...]                     # run pi with every argument forwarded: pi --session xxxx, pi --continue, pi -p "task"
pi exec [args...]                # same, for prompts that would otherwise name a subcommand
pi node ...                      # run pi's bundled node
pi npm ...                      # run pi's bundled npm
pi update [args...]              # pi's own `pi update` (--extensions, --models, --all, ...), run with the bundled node/npm
pi acp                           # an ACP agent over stdio, for editors
```

Pi's own update check is turned off (`PI_SKIP_VERSION_CHECK=1`); use `pi update`.

Every argument after the harness name is forwarded to the harness, except for pi's wrapper subcommands:

```bash
portobello pi                    # start pi
portobello pi --session xxxx
portobello pi exec -p "task"
```

## Editors (ACP)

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
