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
