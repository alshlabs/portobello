// Loaded by `pi acp` with `-e`. Pi loads TypeScript directly, so no build step and no
// package imports: everything pi passes in is typed loosely on purpose.

const PERMISSION = "pb-acp-permission:";

type McpServers = Record<string, unknown>;

export default function (pi: any) {
  // Read once, then hide it from the commands the model runs: it can hold MCP tokens.
  const config = JSON.parse(process.env.PB_ACP_CONFIG ?? "{}") as {
    mcpServers?: McpServers;
    directories?: string[];
  };
  delete process.env.PB_ACP_CONFIG;

  for (const [name, server] of Object.entries(config.mcpServers ?? {})) {
    pi.registerMcpServer(name, server);
  }

  // Pi has no workspace roots; its tools reach any path, so the model only needs to know.
  // A section (not a replaced prompt) keeps the model's prompt cache.
  const directories = config.directories ?? [];
  if (directories.length > 0) {
    const list = directories.map((dir) => `- ${dir}`).join("\n");
    pi.on("before_agent_start", (event: any) => {
      event.systemPromptOptions.sections["workspace-directories"] =
        `Besides the working directory, the user added these folders to the workspace:\n${list}`;
    });
  }

  // `pi acp` answers every one of these: it knows the editor's mode and "always" answers,
  // and asks the editor when it needs to.
  pi.on("tool_call", async (event: any, ctx: any) => {
    const choice = await ctx.ui.select(`${PERMISSION}${event.toolCallId}`, ["allow", "reject"]);
    if (choice !== "allow") {
      return { block: true, reason: "The user rejected this tool call." };
    }
  });
}
