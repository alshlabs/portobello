// Loaded by `pi acp` with `-e`. Pi loads TypeScript directly, so no build step and no
// package imports: everything pi passes in is typed loosely on purpose.

const PERMISSION = "pb-acp-permission:";
const SUBAGENT = "pb-acp-subagent:";

type McpServers = Record<string, unknown>;

const subagentParameters = {
  type: "object",
  properties: {
    task: { type: "string", description: "The instructions for the helper." },
    title: { type: "string", description: "A short display name for the helper." },
    description: { type: "string", description: "What the helper is for." },
    session: { type: "string", description: "The id of an earlier helper to give more work." },
  },
  required: ["task"],
};

export default function (pi: any) {
  // Read once, then hide it from the commands the model runs: it can hold MCP tokens.
  const config = JSON.parse(process.env.PB_ACP_CONFIG ?? "{}") as {
    mcpServers?: McpServers;
    directories?: string[];
    subagents?: boolean;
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

  if (config.subagents) {
    pi.registerTool({
      name: "subagent",
      label: "Subagent",
      description:
        "Delegate a task to a helper session with its own context. Returns the helper's final text. Use the session id from an earlier call to give the same helper more work.",
      promptSnippet: "Delegate a task to a helper session and return its result",
      parameters: subagentParameters,
      async execute(toolCallId: string, params: any, signal: any, _onUpdate: any, ctx: any) {
        const payload = JSON.stringify({
          toolCallId,
          task: params.task,
          title: params.title,
          description: params.description,
          session: params.session,
        });
        const answer = await ctx.ui.input(`${SUBAGENT}${payload}`, "subagent", { signal });
        if (!answer) {
          throw new Error("the subagent was cancelled");
        }
        const result = JSON.parse(answer) as {
          ok: boolean;
          sessionId?: string;
          text?: string;
          stopReason?: string;
          usage?: { provider?: string; model?: string; usage?: unknown; note?: string };
          error?: string;
        };
        if (!result.ok) {
          throw new Error(result.error ?? "the subagent failed");
        }
        if (result.usage?.provider && result.usage.model && result.usage.usage) {
          pi.appendUsage({
            kind: "subagent",
            provider: result.usage.provider,
            model: result.usage.model,
            usage: result.usage.usage,
            note: params.title ?? params.description ?? result.usage.note,
          });
        }
        return {
          content: [{ type: "text", text: result.text ?? "" }],
          details: { sessionId: result.sessionId },
        };
      },
    });
  }
}
