import type { CliAgentAccess } from "../ipc/client";
import type { AgentStatus, CliAgent, CliKind, CliModel, Effort } from "../ipc/types";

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

export const EFFORT_NAMES: Readonly<Record<Effort, string>> = {
  none: "None",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "X-high",
  max: "Max",
};

/** The agent and model in use, in a few words. Null when neither is known. */
export function agentLabel(status: AgentStatus | null, model = status?.model): string | null {
  const name = status?.cli && CLI_NAMES[status.cli];
  return [name, model].filter(Boolean).join(" · ") || null;
}

/** The saved effort, if it was chosen for this agent and the model lists it. */
export function effortFor(
  status: AgentStatus | null,
  kind: CliKind,
  models: readonly CliModel[],
  model: string | null,
): Effort | null {
  if (status?.cli !== kind || !status.effort) return null;
  const next = models.find(({ id, isDefault }) => (model === null ? isDefault : id === model));
  return next?.efforts.includes(status.effort) ? status.effort : null;
}

export interface SharedChecks extends CliAgentAccess {
  /** The next check of this agent takes this answer and starts nothing. */
  answerNext(found: CliAgent): void;
  /** Hears every answer from a program, whoever asked. Gives what stops it. */
  onAnswer(hear: (found: CliAgent, check: number) => void): () => void;
  /** The number of the newest check begun. */
  begun(): number;
}

/** A second check of an agent ends the first in the host, so callers join the one still out. */
export function shareChecks(agents: CliAgentAccess): SharedChecks {
  const out = new Map<CliKind, Promise<CliAgent>>();
  const next = new Map<CliKind, CliAgent>();
  const hearers = new Set<(found: CliAgent, check: number) => void>();
  let checks = 0;
  /** Call as a check begins, as that is when it is numbered. */
  const teller = () => {
    const check = ++checks;
    return <T extends CliAgent | null>(found: T) => {
      if (found) for (const hear of hearers) hear(found, check);
      return found;
    };
  };
  let pickedByHand = false;
  return {
    ...agents,
    choose(kind, model, effort) {
      pickedByHand = true;
      return agents.choose(kind, model, effort);
    },
    // Whoever picked by hand had a menu already, so a kept answer would be heard late.
    answerNext: (found) => void (pickedByHand || next.set(found.kind, found)),
    begun: () => checks,
    onAnswer(hear) {
      hearers.add(hear);
      return () => void hearers.delete(hear);
    },
    check(kind) {
      const given = next.get(kind);
      if (next.delete(kind) && given) return Promise.resolve(given);
      const waiting = out.get(kind);
      if (waiting) return waiting;
      const look: Promise<CliAgent> = agents
        .check(kind)
        .then(teller())
        .finally(() => {
          if (out.get(kind) === look) out.delete(kind);
        });
      out.set(kind, look);
      return look;
    },
    pickProgram(kind) {
      // The host's look after a pick ends the older one.
      out.delete(kind);
      next.delete(kind);
      return agents.pickProgram(kind).then(teller());
    },
  };
}

/** Saves the first agent ready with a sign-in. The host keeps anything saved by then. */
export async function chooseFirstReady(
  agents: SharedChecks,
  isWanted: () => boolean,
): Promise<AgentStatus | null> {
  const checks = CLI_KINDS.map((kind) => agents.check(kind).catch(() => null));
  for (const check of checks) {
    const found = await check;
    // Anything else bills the person, so only they pick it.
    if (found?.state.status !== "ready" || found.state.billing !== "sign_in") continue;
    if (!isWanted()) return null;
    const status = await agents.chooseFirst(found.kind);
    // The menu appears now and asks about this agent, so it gets this answer.
    if (status.cli === found.kind) agents.answerNext(found);
    return status;
  }
  return null;
}
