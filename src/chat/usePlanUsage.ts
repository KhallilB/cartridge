import { useCallback, useRef, useState } from "react";
import type { CliAgentAccess } from "../ipc/client";
import type { CliKind, PlanUsage } from "../ipc/types";
import { type Plan, afterRead } from "./usage";

const NOT_AVAILABLE: PlanUsage = { status: "not_available" };

/** The plan of the agent in use, and how to read it again. Nothing here is saved. */
export function usePlanUsage(agents: CliAgentAccess | undefined, used: CliKind | null) {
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
  return { plan: used ? plans[used] : undefined, read };
}
