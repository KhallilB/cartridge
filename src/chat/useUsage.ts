import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { CliAgentAccess } from "../ipc/client";
import type { ChatUsage, CliKind, PlanUsage, StudioEvent } from "../ipc/types";
import { type Plan, afterRead, afterReply, endsChat } from "./usage";

const NOT_AVAILABLE: PlanUsage = { status: "not_available" };

/** How much of the plan and of this chat is used. Nothing here is saved. */
export function useUsage(
  agents: CliAgentAccess | undefined,
  used: CliKind | null,
  activity: readonly StudioEvent[],
) {
  const [plans, setPlans] = useState<Partial<Record<CliKind, Plan>>>({});
  const reads = useRef<Partial<Record<CliKind, number>>>({});
  const read = useCallback(
    async (kind: CliKind) => {
      const turn = (reads.current[kind] ?? 0) + 1;
      reads.current[kind] = turn;
      const found = await agents?.planUsage?.(kind).catch(() => NOT_AVAILABLE);
      // A newer read ends this one in the host, so only the newest answer counts.
      if (reads.current[kind] !== turn) return;
      setPlans((prev) => ({ ...prev, [kind]: afterRead(prev[kind], found ?? NOT_AVAILABLE) }));
    },
    [agents],
  );
  const [tokens, setTokens] = useState<ChatUsage["tokens"]>(null);
  const ended = activity.filter(endsChat).at(-1)?.seq;
  // Only a newer end counts, as an old one drops out of the activity.
  useLayoutEffect(() => {
    if (ended !== undefined) setTokens(null);
  }, [ended]);
  /** Takes what came with a reply from this agent. */
  const heard = useCallback((kind: CliKind | null, told: ChatUsage) => {
    if (told.tokens) setTokens(told.tokens);
    if (kind) setPlans((prev) => ({ ...prev, [kind]: afterReply(prev[kind], told.limits) }));
  }, []);
  return { plan: used ? plans[used] : undefined, tokens, read, heard };
}
