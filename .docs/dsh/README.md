# DeepSeek Harness (`dsh`)

[DeepSeek Harness](https://www.npmjs.com/package/@deepseek-ai/dsh) (`@deepseek-ai/dsh`), bundled with its own Node.js, npm and pnpm.

Every argument after the harness name is forwarded to the harness:

```bash
portobello dsh web               # start dsh's web UI
portobello dsh headless "task"
```

## Portable commands

dsh has a `portable` subcommand to reach its bundled tools:

```bash
dsh portable version             # show the installed and latest dsh versions
dsh portable update              # reinstall Node.js LTS, dsh and pnpm if npm has a newer dsh
dsh portable update --force      # reinstall even if dsh is up to date (e.g. to pick up a new Node.js LTS)
dsh portable update --check      # only check for a newer dsh (same as `dsh portable version`)
dsh portable node ...            # run dsh's bundled node
dsh portable npm ...             # run dsh's bundled npm
dsh portable pnpm ...            # run dsh's bundled pnpm
```

## Updating

```bash
dsh portable update              # `dsh update` is passed to dsh itself
```

To start a harness from scratch, delete its folder (`$PORTOBELLO_HOME/dsh`). It's reinstalled the next time you run it.
