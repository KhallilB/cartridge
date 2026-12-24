import type { StudioClient } from "../ipc/client";
import { parseEntitySearchResponse } from "../ipc/contracts";
import type { EntitySchema } from "../ipc/types";
import type { RecordView } from "../outcome/model";
import { previewEdits } from "../outcome/usePreview";
import {
  type EntityRecord,
  parseEntityGetBatchResponse,
  parseEntityGetResponse,
  recordLabel,
} from "./model";

export interface NamedRecord {
  readonly record: EntityRecord;
  /** Field name to the name behind its number, at the same version. */
  readonly names: Readonly<Record<string, string>>;
}

/** The most records one request may ask for. */
const BATCH_IDS = 100;

/** Records of one kind at one version, by id. */
export async function readRecords(
  client: StudioClient,
  projectId: string,
  schemaId: string,
  ids: readonly string[],
  rev: number,
): Promise<ReadonlyMap<string, NamedRecord>> {
  const records = new Map<string, NamedRecord>();
  for (let at = 0; at < ids.length; at += BATCH_IDS) {
    const raw = await client.invokeCommand("entity_get_batch", {
      project_id: projectId,
      schema_id: schemaId,
      entity_ids: ids.slice(at, at + BATCH_IDS),
      rev,
    });
    const parsed = parseEntityGetBatchResponse(raw);
    if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
    const { records: read, names } = parsed.value;
    read.forEach((record, i) => records.set(record.id, { record, names: names[i] ?? {} }));
  }
  return records;
}

/** Those of one kind whose name another record of that kind has too, in the game at `rev`. */
export async function withSharedNames(
  client: StudioClient,
  projectId: string,
  schema: EntitySchema,
  records: readonly EntityRecord[],
  rev: number,
): Promise<readonly EntityRecord[]> {
  const names = [...new Set(records.map((record) => recordLabel(schema, record)))];
  const uses = await Promise.all(
    names.map(async (query) => {
      const request = { project_id: projectId, schema_id: schema.id, query, rev, limit: BATCH_IDS };
      const answer = parseEntitySearchResponse(
        await client.invokeCommand("entity_search", request),
      );
      return answer.ok ? answer.value.items.filter(({ label }) => label === query).length : 0;
    }),
  );
  const shared = new Set(names.filter((_, i) => (uses[i] ?? 0) > 1));
  return records.filter((record) => shared.has(recordLabel(schema, record)));
}

/** One record as it is. If its outcome can't be worked out, its values still open. */
export async function readRecord(
  client: StudioClient,
  projectId: string,
  schemaId: string,
  entityId: string,
  rev: number,
): Promise<RecordView> {
  const asItIs = [{ schemaId, entityId, fields: {} }];
  const previews = await previewEdits(client, projectId, rev, asItIs).catch(() => []);
  const [preview] = previews;
  if (preview) return preview.before;

  const raw = await client.invokeCommand("entity_get", {
    project_id: projectId,
    schema_id: schemaId,
    entity_id: entityId,
    rev,
  });
  const parsed = parseEntityGetResponse(raw);
  if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: "The answer couldn't be read" };
  const { project_id, rev: readRev, ...detail } = parsed.value;
  const { schema_id, id } = detail.record;
  if (project_id !== projectId || readRev !== rev || schema_id !== schemaId || id !== entityId)
    throw { code: "INVALID_RESPONSE", message: "The answer was for a different record" };
  return { ...detail, outcome: null };
}
