import type { AgentAccess, CliAgentAccess } from "../ipc/client";
import type { AgentStatus, CliAgent, CliKind } from "../ipc/types";

export const CLI_NAMES = { claude_code: "Claude Code", codex: "Codex" } as const;

const FIRST_USE_ORDER: readonly CliKind[] = ["claude_code", "codex"];

/** What a reply bills, when the agent's own sign-in doesn't cover it. */
export const BILLED = {
  sign_in: null,
  api_key: "uses an API key",
  other: "uses another service",
} as const;

/** The agent and model in use, in a few words. Null when neither is known. */
export function agentLabel(status: AgentStatus | null): string | null {
  const name = status?.cli && CLI_NAMES[status.cli];
  return [name, status?.model].filter(Boolean).join(" · ") || null;
}

/** A second check of an agent ends the first in the host, so callers join the one still out. */
export function shareChecks(agents: CliAgentAccess): CliAgentAccess {
  const out = new Map<CliKind, Promise<CliAgent>>();
  return {
    ...agents,
    check(kind) {
      const waiting = out.get(kind);
      if (waiting) return waiting;
      const look: Promise<CliAgent> = agents.check(kind).finally(() => {
        if (out.get(kind) === look) out.delete(kind);
      });
      out.set(kind, look);
      return look;
    },
    pickProgram(kind) {
      // The host's look after a pick ends the older one.
      out.delete(kind);
      return agents.pickProgram(kind);
    },
  };
}

/** Saves the first agent ready with a sign-in, unless something is set up by then. */
export async function chooseFirstReady(
  agents: CliAgentAccess,
  agent: AgentAccess,
  isWanted: () => boolean,
): Promise<AgentStatus | null> {
  const checks = FIRST_USE_ORDER.map((kind) => agents.check(kind).catch(() => null));
  for (const check of checks) {
    const found = await check;
    // Anything else bills the person, so only they pick it.
    if (found?.state.status !== "ready" || found.state.billing !== "sign_in") continue;
    // The person may have set something up while the agents were asked.
    const now = await agent.status();
    if (!isWanted()) return null;
    return now.configured ? now : agents.choose(found.kind, null);
  }
  return null;
}
