import { Button, Table } from "@kb.ui/react";
import { useEffect, useMemo, useState } from "react";
import { formatFieldValue, parseProposalPayload, recordEditsIn } from "../approvals/model";
import { type EntityRecord, fieldValuesEqual, recordLabel, recordLabels } from "../inspector/model";
import { type NamedRecord, readRecords, withSharedNames } from "../inspector/readRecords";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import type { EntitySelection } from "../state/studioStore";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";

export type EditedFields = ReadonlyMap<string, ReadonlyMap<string, ReadonlySet<string>>>;

/** Every field a committed change has touched, by kind and record. */
export function editedFields(proposals: readonly ProposalSummary[]): EditedFields {
  const kinds = new Map<string, Map<string, Set<string>>>();
  for (const { status, patch_json } of proposals) {
    if (status !== "committed") continue;
    for (const { schemaId, entityId, fields } of recordEditsIn(parseProposalPayload(patch_json))) {
      const records = kinds.get(schemaId) ?? new Map<string, Set<string>>();
      kinds.set(schemaId, records);
      const names = records.get(entityId) ?? new Set<string>();
      records.set(entityId, names);
      for (const name of Object.keys(fields)) names.add(name);
    }
  }
  return kinds;
}

interface FieldChange {
  readonly record: EntityRecord;
  readonly field: string;
  readonly before: string;
  readonly after: string;
}

/** In words, as that version named it, or the number where it has no name. */
const shownIn = ({ record, names }: NamedRecord, field: string) =>
  names[field] ?? formatFieldValue(record.fields[field]);

interface Changes {
  readonly found: readonly FieldChange[];
  /** Records whose name another one in the game has. */
  readonly shared: ReadonlySet<EntityRecord>;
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
  const [changes, setChanges] = useState<Changes | null>(null);
  const [error, setError] = useState<string | null>(null);
  const kinds = useMemo(() => [...edited], [edited]);

  useEffect(() => {
    let active = true;
    const load = async () => {
      const found: FieldChange[] = [];
      const shared = new Set<EntityRecord>();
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
            const [was, is] = [old.record.fields[name], now.record.fields[name]];
            if ((!was && !is) || fieldValuesEqual(was, is)) continue;
            const field = schema?.fields.find((f) => f.name === name);
            found.push({
              record: now.record,
              field: field?.label ?? name,
              before: shownIn(old, name),
              after: shownIn(now, name),
            });
          }
        }
        if (!schema) continue;
        const here = new Set(
          found.flatMap((c) => (c.record.schema_id === schemaId ? c.record : [])),
        );
        // Without an answer the names go as they are.
        const same = withSharedNames(client, projectId, schema, [...here], toRev).catch(() => []);
        for (const record of await same) shared.add(record);
      }
      if (!active) return;
      setError(null);
      setChanges({ found, shared });
    };
    load().catch((err) => active && setError(parseErrorPayload(err).message));
    return () => {
      active = false;
    };
  }, [client, fromRev, kinds, projectId, schemas, toRev]);

  if (error) {
    return (
      <SlimAlert tone="danger" title="These versions can't be compared.">
        {error}
      </SlimAlert>
    );
  }
  if (!changes) return null;
  if (changes.found.length === 0) {
    return (
      <p className="wb-empty">
        No edited values differ between these versions. Other values may have changed. Turn on "Show
        bytes" to see every change.
      </p>
    );
  }
  const records = [...new Set(changes.found.map((c) => c.record))];
  const labels = recordLabels(schemas, records, changes.shared);
  const shown = new Map(records.map((record, i) => [record, labels[i]]));
  const open = (record: EntityRecord) => {
    const schema = schemas.find((s) => s.id === record.schema_id);
    const label = recordLabel(schema, record);
    onOpenEntity({ schemaId: record.schema_id, entityId: record.id, label });
  };
  return (
    <Table density="dense">
      <Table.Caption>
        Edited values that changed. Turn on "Show bytes" to see every change.
      </Table.Caption>
      <Table.Head>
        <Table.Row>
          <Table.ColumnHeader>Record</Table.ColumnHeader>
          <Table.ColumnHeader>Value</Table.ColumnHeader>
          <Table.ColumnHeader>{formatVersionLabel(fromRev)}</Table.ColumnHeader>
          <Table.ColumnHeader>{formatVersionLabel(toRev)}</Table.ColumnHeader>
        </Table.Row>
      </Table.Head>
      <Table.Body>
        {changes.found.map((c) => (
          <Table.Row key={`${c.record.schema_id}:${c.record.id}:${c.field}`}>
            <Table.RowHeader>
              <Button
                variant="ghost"
                size="sm"
                aria-label={`Open ${shown.get(c.record)}`}
                onClick={() => open(c.record)}
              >
                {shown.get(c.record)}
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
