import { parseProposalPayload } from "../approvals/model";
import type { EntityResource, ProposalSummary, RecordRef } from "../ipc/types";

/** What a suggestion made in Records does. Once stored, only its words say that. */
export type Change = Pick<EntityResource, "op" | "schema_id" | "id">;
/** By suggestion id. */
export type Changes = ReadonlyMap<string, Change>;

const savedSince = (proposals: readonly ProposalSummary[], rev: number) =>
  proposals.filter((p) => p.status === "committed" && p.expected_revision >= rev);

/** Whether a record read in version `rev` was deleted by a suggestion made in Records. */
export const wasDeleted = (
  { schema_id, id }: RecordRef,
  rev: number,
  proposals: readonly ProposalSummary[],
  changes: Changes,
): boolean =>
  savedSince(proposals, rev).some((p) => {
    const change = changes.get(p.id);
    return change?.op === "delete" && change.schema_id === schema_id && change.id === id;
  });

/**
 * Whether an id read in version `rev` can stand for another record now, as ids can be places in a
 * table. True wherever that can't be ruled out.
 */
export function canBeAnother(
  schemaId: string,
  rev: number,
  proposals: readonly ProposalSummary[],
  changes: Changes,
): boolean {
  return savedSince(proposals, rev).some((p) => {
    const change = changes.get(p.id);
    if (change) return change.op !== "update" && change.schema_id === schemaId;
    const payload = parseProposalPayload(p.patch_json);
    if (!payload.ok) return true;
    switch (payload.value.kind) {
      case "record_edits":
      case "byte_patches":
      case "checkpoint_pin":
        return false;
      case "revert_to_revision": {
        const undone = proposals.filter((it) => it.expected_revision < p.expected_revision);
        return canBeAnother(schemaId, payload.value.targetRevision, undone, changes);
      }
      default:
        return true;
    }
  });
}
