import { type Changes, canBeAnother } from "../inspector/movedRecords";
import type { Next } from "../inspector/useUnsavedEdits";
import type { ProposalSummary } from "../ipc/types";
import type { MapMark } from "./look";
import type { MapState } from "./mapStore";

/** Whether the ids behind a mark, read in version `then`, can be another's in version `now`. */
export const canMarkMove = (
  { record, linked }: MapMark,
  [then, now]: readonly [then: number, now: number],
  proposals: readonly ProposalSummary[],
  changes: Changes,
): boolean =>
  [record, linked].some(
    (ref) => ref !== undefined && canBeAnother(ref.schema_id, then, now, proposals, changes),
  );

/** Whose place on the map can go to another in the next version, among those with your changes. */
export function whoCanMove(
  madeFor: MapState["madeFor"],
  { suggestion, version }: Next,
  headRev: number,
  proposals: readonly ProposalSummary[],
  changes: Changes,
): string | null {
  if (!madeFor) return null;
  const found = proposals.find(({ id }) => id === suggestion);
  // What the inspector itself saves is no suggestion yet, and only changes values.
  if (suggestion !== undefined && !found) return null;
  const undo = { kind: "revert_to_revision", target_revision: version };
  const saved = {
    ...found,
    ...(version !== undefined && { request_id: "", patch_json: JSON.stringify(undo) }),
    status: "committed",
    expected_revision: headRev,
  };
  const isKnown = found !== undefined || version !== undefined;
  const after = isKnown ? [...proposals, saved as ProposalSummary] : proposals;
  const canMove = canMarkMove(madeFor.mark, [madeFor.rev, headRev + 1], after, changes);
  return canMove ? madeFor.mark.name : null;
}
