import { useLayoutEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { ProposalSummary } from "../ipc/types";
import type { AdjustmentStore } from "./adjustments";
import { evaluateProposal, holdOn, newestOf, replacedBy } from "./model";

/** A suggestion that is open somewhere it can be followed to a newer one. */
interface Open {
  readonly id: string | null;
  /** Whether a change to it is on its way, which counts as one. */
  readonly isChanging: () => boolean;
  /** Its place goes to this one. */
  readonly onNewer: (id: string) => void;
}

/**
 * The project's suggestions. A replaced one goes on waiting if you changed it and no message told
 * the agent, so that nothing of yours goes with it. If it is `open` you go on with the newer one.
 */
export function useHeldSuggestions(
  proposals: readonly ProposalSummary[],
  adjustments: AdjustmentStore,
  headRev: number,
  open: Open,
): readonly ProposalSummary[] {
  const held = useSyncExternalStore(adjustments.subscribe, adjustments.held);
  const decisions = useSyncExternalStore(adjustments.subscribe, adjustments.decisions);
  const told = useSyncExternalStore(adjustments.subscribe, adjustments.told);
  const replaced = useMemo(() => {
    const older = proposals.filter((each) => replacedBy(each) !== null);
    const pairs = older.map(({ id }) => [id, newestOf(id, proposals)] as const);
    return new Map(pairs.filter(([id, newer]) => id !== newer));
  }, [proposals]);
  const latest = useRef(open);
  useLayoutEffect(() => {
    latest.current = open;
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: rechecks replaced suggestions when a send fails.
  useLayoutEffect(() => {
    for (const [id, newer] of replaced) {
      const known = held.get(id);
      if (known?.newer === newer || decisions.has(id)) continue;
      const { id: openId, isChanging, onNewer } = latest.current;
      const isOpen = id === openId;
      if (adjustments.isUntold(id) || (isOpen && isChanging()))
        adjustments.hold(id, { newer, isChosen: false });
      else {
        adjustments.forgetReplaced(id);
        if (isOpen) onNewer(newer);
      }
    }
  }, [replaced, held, decisions, told, adjustments]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: as above.
  return useMemo(() => {
    // Already before the effect, or its card would go and take half-typed text along.
    const isHeld = (id: string) =>
      id === open.id || held.has(id) || decisions.has(id) || adjustments.isUntold(id);
    if (![...replaced.keys()].some(isHeld)) return proposals;
    return proposals.map((each) => {
      const newer = proposals.find(({ id }) => id === replaced.get(each.id));
      if (!newer || !isHeld(each.id)) return each;
      return holdOn(each, evaluateProposal(newer, headRev).eligible ? newer.id : null);
    });
  }, [proposals, replaced, held, decisions, told, adjustments, headRev, open.id]);
}
