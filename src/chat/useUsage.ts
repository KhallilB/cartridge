import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { CliAgentAccess } from "../ipc/client";
import type { ChatUsage, CliKind, PlanLimit, PlanUsage, StudioEvent } from "../ipc/types";
import { type Plan, afterRead, afterReply, endsChat, hasReset } from "./usage";

const NOT_AVAILABLE: PlanUsage = { status: "not_available" };
const A_MINUTE = 60_000;

/** How much of the plan and of this chat is used. Nothing here is saved. */
export function useUsage(
  agents: CliAgentAccess | undefined,
  used: CliKind | null,
  activity: readonly StudioEvent[],
) {
  const [plans, setPlans] = useState<Partial<Record<CliKind, Plan>>>({});
  const reads = useRef<Partial<Record<CliKind, number>>>({});
  /** How many replies have named limits. */
  const replies = useRef<Partial<Record<CliKind, number>>>({});
  /** Reset times that no further read is owed. */
  const asked = useRef(new Set<string>());
  const settle = useCallback((kind: CliKind, limits: readonly PlanLimit[]) => {
    const now = Date.now();
    for (const limit of limits) {
      if (hasReset(limit, now)) asked.current.add(`${kind} ${limit.resetsAt}`);
    }
  }, []);
  const read = useCallback(
    async (kind: CliKind, afterReset = false) => {
      const turn = (reads.current[kind] ?? 0) + 1;
      reads.current[kind] = turn;
      const heardBefore = replies.current[kind];
      const found = await agents?.planUsage?.(kind).catch(() => NOT_AVAILABLE);
      // A newer read ends this one in the host, so only the newest answer counts.
      if (reads.current[kind] !== turn) return;
      const usage = found ?? NOT_AVAILABLE;
      // Asking again for one that came back already past would never end.
      if (afterReset && usage.status === "limits") settle(kind, usage.limits);
      const isCrossed = replies.current[kind] !== heardBefore;
      setPlans((prev) => ({
        ...prev,
        [kind]: afterRead(prev[kind], usage, Date.now(), isCrossed),
      }));
    },
    [agents, settle],
  );
  const plan = used ? plans[used] : undefined;
  const [woken, setWoken] = useState(0);
  // Reads the plan again as each reset time passes, once for each.
  // biome-ignore lint/correctness/useExhaustiveDependencies: each waking sets the next alarm.
  useEffect(() => {
    if (!used) return;
    const due = (plan?.limits ?? []).flatMap(({ resetsAt }) =>
      resetsAt === null || asked.current.has(`${used} ${resetsAt}`) ? [] : [resetsAt],
    );
    if (due.length === 0) return;
    const next = Math.min(...due);
    let alarm: ReturnType<typeof setTimeout>;
    const stop = () => {
      clearTimeout(alarm);
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", check);
    };
    // A timer stands still while the computer sleeps, so the clock is looked at again and again.
    const wait = () => {
      alarm = setTimeout(check, Math.min(next * 1000 - Date.now(), A_MINUTE));
    };
    const check = () => {
      clearTimeout(alarm);
      if (Date.now() < next * 1000) return wait();
      stop();
      // One read answers for every reset time that has passed by now.
      settle(used, plan?.limits ?? []);
      void read(used, true);
      setWoken((times) => times + 1);
    };
    wait();
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", check);
    return stop;
  }, [used, plan, read, settle, woken]);
  const [tokens, setTokens] = useState<ChatUsage["tokens"]>(null);
  const ended = activity.filter(endsChat).at(-1)?.seq;
  // Only a newer end counts, as an old one drops out of the activity.
  useLayoutEffect(() => {
    if (ended !== undefined) setTokens(null);
  }, [ended]);
  /** Takes what came with a reply from this agent. */
  const heard = useCallback((kind: CliKind | null, told: ChatUsage) => {
    if (told.tokens) setTokens(told.tokens);
    if (!kind) return;
    if (told.limits.length > 0) replies.current[kind] = (replies.current[kind] ?? 0) + 1;
    setPlans((prev) => ({ ...prev, [kind]: afterReply(prev[kind], told.limits, Date.now()) }));
  }, []);
  return { plan, tokens, read, heard };
}
