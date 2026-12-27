import { useLayoutEffect, useMemo, useSyncExternalStore } from "react";
import type { ProposalSummary } from "../ipc/types";
import type { AdjustmentStore } from "./adjustments";
import { evaluateProposal, holdOn, newestOf, replacedBy } from "./model";

/**
 * The project's suggestions. A replaced one goes on waiting if you changed it and no message told
 * the agent, so that nothing of yours goes with it.
 */
export function useHeldSuggestions(
  proposals: readonly ProposalSummary[],
  adjustments: AdjustmentStore,
  headRev: number,
): readonly ProposalSummary[] {
  const held = useSyncExternalStore(adjustments.subscribe, adjustments.held);
  const isDeciding = useSyncExternalStore(adjustments.subscribe, adjustments.deciding);
  const replaced = useMemo(() => {
    const older = proposals.filter((each) => replacedBy(each) !== null);
    const pairs = older.map(({ id }) => [id, newestOf(id, proposals)] as const);
    return new Map(pairs.filter(([id, newer]) => id !== newer));
  }, [proposals]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: looks again once a decision is over.
  useLayoutEffect(() => {
    for (const [id, newer] of replaced) {
      const known = held.get(id);
      if (known?.newer === newer || adjustments.decision(id)) continue;
      if (adjustments.isUntold(id)) adjustments.hold(id, { newer, isChosen: false });
      else if (known) adjustments.forget(id);
    }
  }, [replaced, held, isDeciding, adjustments]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: as above.
  return useMemo(() => {
    // Already before the effect, or its card would go and take half-typed text along.
    const isHeld = (id: string) =>
      held.has(id) || adjustments.decision(id) !== undefined || adjustments.isUntold(id);
    if (![...replaced.keys()].some(isHeld)) return proposals;
    return proposals.map((each) => {
      const newer = proposals.find(({ id }) => id === replaced.get(each.id));
      if (!newer || !isHeld(each.id)) return each;
      return holdOn(each, evaluateProposal(newer, headRev).eligible ? newer.id : null);
    });
  }, [proposals, replaced, held, isDeciding, adjustments, headRev]);
}
