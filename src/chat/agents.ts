import type { AgentStatus } from "../ipc/types";

export const CLI_NAMES = { claude_code: "Claude Code", codex: "Codex" } as const;

/** The agent and model in use, in a few words. Null when neither is known. */
export function agentLabel(status: AgentStatus | null): string | null {
  const name = status?.cli && CLI_NAMES[status.cli];
  return [name, status?.model].filter(Boolean).join(" · ") || null;
}
