import { Button, Table } from "@kb.ui/react";
import { useEffect, useMemo, useState } from "react";
import { formatFieldValue, parseProposalPayload } from "../approvals/model";
import {
  type EntityRecord,
  fieldValuesEqual,
  parseEntityGetBatchResponse,
  recordLabel,
} from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import type { EntitySelection } from "../state/studioStore";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";

const BATCH_IDS = 100;

export type EditedFields = ReadonlyMap<string, ReadonlyMap<string, ReadonlySet<string>>>;

/** Every field a committed change has touched, by kind and record. */
export function editedFields(proposals: readonly ProposalSummary[]): EditedFields {
  const kinds = new Map<string, Map<string, Set<string>>>();
  for (const { status, patch_json } of proposals) {
    const parsed = status === "committed" ? parseProposalPayload(patch_json) : null;
    if (!parsed?.ok || parsed.value.kind !== "entity_fields") continue;
    const { schemaId, entityId, fields } = parsed.value;
    const records = kinds.get(schemaId) ?? new Map<string, Set<string>>();
    kinds.set(schemaId, records);
    const names = records.get(entityId) ?? new Set<string>();
    records.set(entityId, names);
    for (const name of Object.keys(fields)) names.add(name);
  }
  return kinds;
}

interface FieldChange {
  readonly schemaId: string;
  readonly entityId: string;
  readonly record: string;
  readonly field: string;
  readonly before: string;
  readonly after: string;
}

async function readRecords(
  client: StudioClient,
  projectId: string,
  schemaId: string,
  ids: readonly string[],
  rev: number,
): Promise<ReadonlyMap<string, EntityRecord>> {
  const records = new Map<string, EntityRecord>();
  for (let at = 0; at < ids.length; at += BATCH_IDS) {
    const raw = await client.invokeCommand("entity_get_batch", {
      project_id: projectId,
      schema_id: schemaId,
      entity_ids: ids.slice(at, at + BATCH_IDS),
      rev,
    });
    const parsed = parseEntityGetBatchResponse(raw);
    if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
    for (const record of parsed.value.records) records.set(record.id, record);
  }
  return records;
}

export interface FieldChangesProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly fromRev: number;
  readonly toRev: number;
  readonly edited: EditedFields;
  readonly schemas: readonly EntitySchema[];
  readonly onOpenEntity: (selection: EntitySelection) => void;
}

/** Reads each touched field at both versions, so undone edits drop out by themselves. */
export function FieldChanges(props: FieldChangesProps) {
  const { client, projectId, fromRev, toRev, edited, schemas, onOpenEntity } = props;
  const [changes, setChanges] = useState<readonly FieldChange[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const kinds = useMemo(() => [...edited], [edited]);

  useEffect(() => {
    let active = true;
    const load = async () => {
      const found: FieldChange[] = [];
      for (const [schemaId, records] of kinds) {
        const ids = [...records.keys()];
        const schema = schemas.find((s) => s.id === schemaId);
        const [before, after] = await Promise.all([
          readRecords(client, projectId, schemaId, ids, fromRev),
          readRecords(client, projectId, schemaId, ids, toRev),
        ]);
        for (const [entityId, names] of records) {
          const [old, now] = [before.get(entityId), after.get(entityId)];
          if (!old || !now) continue;
          for (const name of names) {
            const [was, is] = [old.fields[name], now.fields[name]];
            if ((!was && !is) || fieldValuesEqual(was, is)) continue;
            found.push({
              schemaId,
              entityId,
              record: recordLabel(schema, now),
              field: schema?.fields.find((f) => f.name === name)?.label ?? name,
              before: formatFieldValue(was),
              after: formatFieldValue(is),
            });
          }
        }
      }
      if (!active) return;
      setError(null);
      setChanges(found);
    };
    load().catch((err) => active && setError(parseErrorPayload(err).message));
    return () => {
      active = false;
    };
  }, [client, fromRev, kinds, projectId, schemas, toRev]);

  if (error) {
    return (
      <SlimAlert tone="danger" title="These fields can't be compared.">
        {error}
      </SlimAlert>
    );
  }
  if (!changes) return null;
  if (changes.length === 0) {
    return (
      <p className="wb-empty">
        No edited field differs between these versions. Other changes may exist, and Raw bytes shows
        them all.
      </p>
    );
  }
  return (
    <Table density="dense">
      <Table.Caption>Edited fields. Raw bytes shows every change.</Table.Caption>
      <Table.Head>
        <Table.Row>
          <Table.ColumnHeader>Record</Table.ColumnHeader>
          <Table.ColumnHeader>Field</Table.ColumnHeader>
          <Table.ColumnHeader>{formatVersionLabel(fromRev)}</Table.ColumnHeader>
          <Table.ColumnHeader>{formatVersionLabel(toRev)}</Table.ColumnHeader>
        </Table.Row>
      </Table.Head>
      <Table.Body>
        {changes.map((c) => (
          <Table.Row key={`${c.schemaId}:${c.entityId}:${c.field}`}>
            <Table.RowHeader>
              <Button
                variant="ghost"
                size="sm"
                aria-label={`Open ${c.record}`}
                onClick={() =>
                  onOpenEntity({ schemaId: c.schemaId, entityId: c.entityId, label: c.record })
                }
              >
                {c.record}
              </Button>
            </Table.RowHeader>
            <Table.Cell>{c.field}</Table.Cell>
            <Table.Cell className="crt-voice-counts">{c.before}</Table.Cell>
            <Table.Cell className="crt-voice-counts">{c.after}</Table.Cell>
          </Table.Row>
        ))}
      </Table.Body>
    </Table>
  );
}
