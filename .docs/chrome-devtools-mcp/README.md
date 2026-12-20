# Chrome DevTools MCP (`chrome-devtools-mcp`)

[chrome-devtools-mcp](https://www.npmjs.com/package/chrome-devtools-mcp), bundled with its own Node.js and npm.

Every argument after the command name is forwarded to the server:

```bash
portobello chrome-devtools-mcp --browser-url http://127.0.0.1:9222
```

## Updating

```bash
chrome-devtools-mcp update              # reinstall Node.js LTS and chrome-devtools-mcp if npm has a newer version
chrome-devtools-mcp update --force      # reinstall even if up to date
chrome-devtools-mcp update --check      # only check for a newer version
```

An update deletes the Node.js install under `$PORTOBELLO_HOME/chrome-devtools-mcp` and
reinstalls it from scratch, then runs a fresh global `npm install`.

To start from scratch, delete `$PORTOBELLO_HOME/chrome-devtools-mcp`. It's reinstalled the next time you run it.
