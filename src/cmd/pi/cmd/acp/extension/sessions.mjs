// Run by `pi acp`, not loaded by pi: `node sessions.mjs <pi SDK index.js> <command> [args]`.
// Uses pi's own session code so folders, settings and file migrations match pi's. Prints one
// JSON value on stdout.
//
//   list [cwd]       sessions of `cwd`, or of every folder, newest first
//   find <cwd> <id>  the session file of `id` in `cwd`, or null
//   delete <id>      deletes the session's file and its subagents' (`<id>.sub<n>`); null when
//                    there is none
//   title <id> <t>   stores a title for a session pi is not running; null when there is none

import { unlinkSync } from "node:fs";
import { homedir } from "node:os";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [sdk, command, ...args] = process.argv.slice(2);
const { SessionManager, SettingsManager, getAgentDir } = await import(pathToFileURL(sdk).href);

// Pi's own order: `--session-dir` (never passed by `pi acp`), the environment, then settings.
const env = process.env.PI_CODING_AGENT_SESSION_DIR;
const dir = env
  ? resolve(env.replace(/^~(?=$|[\\/])/, homedir()))
  : SettingsManager.create(process.cwd(), getAgentDir()).getSessionDir();

const byId = async (id) => (await SessionManager.listAll(dir)).filter((s) => s.id === id);

let out = null;
switch (command) {
  case "list": {
    const sessions = args[0] ? await SessionManager.list(args[0], dir) : await SessionManager.listAll(dir);
    sessions.sort((a, b) => b.modified - a.modified);
    out = sessions.map(({ id, cwd, name, firstMessage, modified }) => ({ id, cwd, name, firstMessage, modified }));
    break;
  }
  case "find":
    out = SessionManager.findById(args[0], args[1], dir) ?? null;
    break;
  case "delete": {
    const prefix = `${args[0]}.sub`;
    const child = (id) => id.startsWith(prefix) && /^\d+$/.test(id.slice(prefix.length));
    for (const session of await SessionManager.listAll(dir)) {
      if (session.id === args[0] || child(session.id)) {
        unlinkSync(session.path);
        out = args[0];
      }
    }
    break;
  }
  case "title":
    for (const session of await byId(args[0])) {
      SessionManager.open(session.path, dir).appendSessionInfo(args[1]);
      out = args[1];
    }
    break;
  default:
    throw new Error(`unknown command ${command}`);
}
process.stdout.write(JSON.stringify(out) + "\n");
