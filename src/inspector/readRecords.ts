import type { StudioClient } from "../ipc/client";
import type { RecordView } from "../outcome/model";
import { previewEdits } from "../outcome/usePreview";
import { type EntityRecord, parseEntityGetBatchResponse, parseEntityGetResponse } from "./model";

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
