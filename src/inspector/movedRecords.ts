import { parseProposalPayload } from "../approvals/model";
import type { EntityResource, ProposalSummary, RecordRef } from "../ipc/types";

/** What a suggestion made in Records does. Once stored, only its words say that. */
export type Change = Pick<EntityResource, "op" | "schema_id" | "id">;
/** By request id, which is known before there is an answer. */
export type Changes = ReadonlyMap<string, Change>;

/** Whether a record read in version `rev` was deleted by a suggestion made in Records. */
export const wasDeleted = (
  { schema_id, id }: RecordRef,
  rev: number,
  proposals: readonly ProposalSummary[],
  changes: Changes,
): boolean =>
  proposals.some((p) => {
    if (p.status !== "committed" || p.expected_revision < rev) return false;
    const change = changes.get(p.request_id);
    return change?.op === "delete" && change.schema_id === schema_id && change.id === id;
  });

/**
 * Whether an id read in version `then` can stand for another record in version `now`, as ids can
 * be places in a table. Only what is known to move no record rules that out.
 */
export function canBeAnother(
  schemaId: string,
  then: number,
  now: number,
  proposals: readonly ProposalSummary[],
  changes: Changes,
): boolean {
  /** An older version whose ids mean the same as in `version`, or null when none is known. */
  const sameAs = (version: number): number | null => {
    const before = version - 1;
    for (const p of proposals) {
      if (p.status !== "committed" || p.expected_revision !== before) continue;
      const change = changes.get(p.request_id);
      if (change) return change.op === "update" || change.schema_id !== schemaId ? before : null;
      const payload = parseProposalPayload(p.patch_json);
      if (!payload.ok) return null;
      const { value } = payload;
      if (value.kind === "record_edits") return before;
      if (value.kind === "revert_to_revision")
        return value.targetRevision < version ? value.targetRevision : null;
      // Naming a checkpoint saves no version, so another one can be behind this.
      if (value.kind !== "checkpoint_pin") return null;
    }
    return null;
  };
  // Both go back until they meet, or one can go no further.
  let [older, newer] = [Math.min(then, now), Math.max(then, now)];
  while (older !== newer) {
    const back = sameAs(newer);
    if (back === null) return true;
    [older, newer] = [Math.min(older, back), Math.max(older, back)];
  }
  return false;
}
