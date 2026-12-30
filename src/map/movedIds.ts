import { parseProposalPayload } from "../approvals/model";
import type { ProposalSummary } from "../ipc/types";

/**
 * Whether an id read in version `from` can be someone else's in version `to`, as ids can be places
 * in a list. Only changes to values are sure to leave everyone where they are.
 */
export function canIdsMove(
  proposals: readonly ProposalSummary[],
  from: number,
  to: number,
): boolean {
  return proposals.some(({ status, expected_revision: at, patch_json }) => {
    if (status !== "committed" || at < from || at >= to) return false;
    const payload = parseProposalPayload(patch_json);
    if (!payload.ok) return true;
    const { value } = payload;
    if (value.kind === "revert_to_revision") return canIdsMove(proposals, value.targetRevision, at);
    return value.kind !== "record_edits" && value.kind !== "checkpoint_pin";
  });
}
