import type { CliAgentAccess } from "../ipc/client";
import type { AgentStatus, CliAgent, CliKind } from "../ipc/types";

export const CLI_NAMES = { claude_code: "Claude Code", codex: "Codex" } as const;
/** What the person runs, since Cartridge never signs in for them. */
export const SIGN_IN = { claude_code: "claude auth login", codex: "codex login" } as const;

/** Also the order first use tries them in. */
export const CLI_KINDS: readonly CliKind[] = ["claude_code", "codex"];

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

/** Saves the first agent ready with a sign-in. The host keeps anything saved by then. */
export async function chooseFirstReady(
  agents: CliAgentAccess,
  isWanted: () => boolean,
): Promise<AgentStatus | null> {
  const checks = CLI_KINDS.map((kind) => agents.check(kind).catch(() => null));
  for (const check of checks) {
    const found = await check;
    // Anything else bills the person, so only they pick it.
    if (found?.state.status !== "ready" || found.state.billing !== "sign_in") continue;
    return isWanted() ? agents.chooseFirst(found.kind) : null;
  }
  return null;
}
