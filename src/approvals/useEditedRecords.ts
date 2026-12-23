import { useEffect, useState } from "react";
import type { EntityRecord } from "../inspector/model";
import { readRecords } from "../inspector/readRecords";
import type { StudioClient } from "../ipc/client";
import type { RecordEdit } from "./model";

const NO_RECORDS: readonly EntityRecord[] = [];

/** The records these edits change, as they were at `rev`. Kinds that can't be read are left out. */
export function useEditedRecords(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  edits: readonly RecordEdit[],
): readonly EntityRecord[] {
  const [held, setHeld] = useState({ projectId, rev, edits, records: NO_RECORDS });
  useEffect(() => {
    if (!client || edits.length === 0) return;
    let active = true;
    const kinds = new Map<string, string[]>();
    for (const { schemaId, entityId } of edits)
      kinds.set(schemaId, [...(kinds.get(schemaId) ?? []), entityId]);
    const reads = [...kinds].map(([schemaId, ids]) =>
      readRecords(client, projectId, schemaId, ids, rev),
    );
    void Promise.allSettled(reads).then((results) => {
      if (!active) return;
      const read = results.flatMap((r) => (r.status === "fulfilled" ? [...r.value.values()] : []));
      setHeld({ projectId, rev, edits, records: read.map(({ record }) => record) });
    });
    return () => {
      active = false;
    };
  }, [client, projectId, rev, edits]);
  const current = held.projectId === projectId && held.rev === rev && held.edits === edits;
  return current ? held.records : NO_RECORDS;
}
