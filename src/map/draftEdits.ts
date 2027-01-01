import type { RecordEdit } from "../approvals/model";
import { type FieldValue, fieldValuesEqual, isReplacementMemberField } from "../inspector/model";
import type { EntitySchema } from "../ipc/types";
import { type PreviewRecord, type RecordRef, isStillThere, memberName } from "../outcome/model";

type Edits = readonly RecordEdit[];
type Fields = RecordEdit["fields"];

const isFor = (edit: RecordEdit, ref: RecordRef) =>
  edit.schemaId === ref.schema_id && edit.entityId === ref.id;

export const fieldsFor = (edits: Edits, ref: RecordRef): Fields =>
  edits.find((edit) => isFor(edit, ref))?.fields ?? {};

/** Sets one value. One that is back to `base` is no change, and nor is a record without any. */
export function mergeEdit(
  edits: Edits,
  ref: RecordRef,
  field: string,
  value: FieldValue,
  base: FieldValue | undefined,
): Edits {
  const { [field]: _, ...rest } = fieldsFor(edits, ref);
  const fields = fieldValuesEqual(base, value) ? rest : { ...rest, [field]: value };
  const others = edits.filter((edit) => !isFor(edit, ref));
  if (Object.keys(fields).length === 0) return others;
  return [...others, { schemaId: ref.schema_id, entityId: ref.id, fields }];
}

/** Drops these pending field keys from `ref` without disturbing other records. */
export function dropFields(edits: Edits, ref: RecordRef, fieldsToDrop: readonly string[]): Edits {
  if (fieldsToDrop.length === 0) return edits;
  const current = fieldsFor(edits, ref);
  const dropSet = new Set(fieldsToDrop);
  const kept = Object.entries(current).filter(([name]) => !dropSet.has(name));
  if (kept.length === Object.keys(current).length) return edits;
  const others = edits.filter((edit) => !isFor(edit, ref));
  if (kept.length === 0) return others;
  return [
    ...others,
    { schemaId: ref.schema_id, entityId: ref.id, fields: Object.fromEntries(kept) },
  ];
}

/** Drops the values that `known` has too. Gives back the same list if it has none. */
function without(
  edits: Edits,
  known: (edit: RecordEdit) => Fields | undefined,
  keep?: (edit: RecordEdit, name: string) => boolean,
): Edits {
  const left = edits.flatMap((edit) => {
    const has = known(edit) ?? {};
    const kept = Object.entries(edit.fields).filter(
      ([name, value]) => Boolean(keep?.(edit, name)) || !fieldValuesEqual(has[name], value),
    );
    if (kept.length === Object.keys(edit.fields).length) return [edit];
    return kept.length > 0 ? [{ ...edit, fields: Object.fromEntries(kept) }] : [];
  });
  return left.length === edits.length && left.every((edit, i) => edit === edits[i]) ? edits : left;
}

/** What is still a change in the version these records are read from. */
export const rebaseEdits = (
  edits: Edits,
  now: readonly PreviewRecord[],
  schemas?: readonly EntitySchema[],
): Edits =>
  without(
    edits,
    ({ schemaId, entityId }) => {
      const found = now.find((r) => r.schema_id === schemaId && r.entity_id === entityId);
      return found?.before.record.fields;
    },
    (edit, name) => {
      const schema = schemas?.find((s) => s.id === edit.schemaId);
      return isReplacementMemberField(schema, edit.fields, name);
    },
  );

/** What is still to be saved. A value changed again since then is. */
export const withoutSaved = (edits: Edits, saved: Edits): Edits =>
  without(edits, ({ schemaId, entityId }) =>
    fieldsFor(saved, { schema_id: schemaId, id: entityId }),
  );

function labelOf(schemas: readonly EntitySchema[], schemaId: string, name: string): string {
  const known = schemas.find(({ id }) => id === schemaId)?.fields;
  const field = known?.find((each) => each.name === name);
  const { member = null, group } = field?.display ?? {};
  const label = field?.label ?? name;
  return member === null ? label : `${memberName(group, member)} ${label}`;
}

export const labelsOf = (edits: Edits, schemas: readonly EntitySchema[]): readonly string[] =>
  edits.flatMap(({ schemaId, fields }) =>
    Object.keys(fields).map((name) => labelOf(schemas, schemaId, name)),
  );

/**
 * What approving would lose of `yours`, by name: changes to a value that is gone `after` it. Any
 * other change stays unsaved, on top of the new version.
 */
export const lostOnApprove = (
  yours: Edits,
  after: readonly PreviewRecord[],
  schemas: readonly EntitySchema[],
): readonly string[] =>
  after.flatMap((record) => {
    const gone = Object.keys(
      fieldsFor(yours, { schema_id: record.schema_id, id: record.entity_id }),
    );
    return gone
      .filter((name) => !isStillThere(record, name))
      .map((name) => labelOf(schemas, record.schema_id, name));
  });
