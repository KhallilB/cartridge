import { useEffect, useRef, useState } from "react";
import {
  type EntityRecord,
  type FieldValue,
  cleanMemberEditsOnOrderChange,
  dependentFieldsToClear,
  fieldValuesEqual,
  isReplacementMemberField,
  recordLabel,
  recordLabels,
  validateDraft,
} from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldAvailability } from "../ipc/types";
import { type PreviewRecord, isStillThere, namesFor, shownValue } from "../outcome/model";
import { type Names, useNames } from "../outcome/useNames";
import type { PictureSource } from "../outcome/usePictures";
import { latestRecords, usePreview } from "../outcome/usePreview";
import {
  type AdjustmentStore,
  type Adjustments,
  type ByRecord,
  NO_ADJUSTMENTS,
  adjustField,
  adjustedEdits,
  clearAdjustmentField,
  recordKey,
  setField,
  useAdjustments,
} from "./adjustments";
import { type RecordEdit, isEditTo } from "./model";
import { askAs } from "./suggestionPreviews";
import { useEditedRecords } from "./useEditedRecords";

type Fields = Readonly<Record<string, FieldValue>>;

export interface SuggestedRecord {
  readonly key: string;
  readonly edit: RecordEdit;
  readonly schema: EntitySchema | undefined;
  readonly name: string;
  /** Its name, with its number when another record here shares it. */
  readonly label: string;
  readonly preview: PreviewRecord;
  readonly values: Fields;
  readonly errors: Readonly<Record<string, string>>;
  /** The values to list: those that change, and any a note is about. */
  readonly listed: ReadonlySet<string>;
  readonly changeCount: number;
  /** Changes to values that are read only by now, in words. */
  readonly readOnlyChanges: readonly { label: string; before: string; after: string }[];
}

export interface SuggestedRecords {
  readonly records: readonly SuggestedRecord[];
  readonly names: Names;
  /** Pictures as they are in the version it was made for. */
  readonly pictures: PictureSource;
  readonly loading: boolean;
  readonly updating: boolean;
  /** Why the change can't be shown, when previewing itself failed. */
  readonly failed: string | null;
  /** Why it can't be saved as it is now. */
  readonly refused: string | null;
  /** True once the person changed what the agent suggested. */
  readonly edited: boolean;
  /** True while text typed on this card can't be read as a value yet. */
  readonly halfTyped: boolean;
  /** What to save once it is edited: what After shows, or every edit if previewing failed. */
  readonly editsToSave: readonly RecordEdit[];
  readonly onChange: (record: SuggestedRecord, field: string, value: FieldValue) => void;
  readonly onClearField: (record: SuggestedRecord, field: string) => void;
  readonly onRawError: (record: SuggestedRecord, field: string, error: string | null) => void;
  /** For what only the chat leaves out, as the box drops it once it is left. */
  readonly onHalfTyped: (record: SuggestedRecord, field: string | null) => void;
  /** What the person changed, as this card shows it. */
  readonly changes: Adjustments;
  /** Goes on showing what this card saved, once it is forgotten everywhere else. */
  readonly onSaved: () => void;
}

const [askInTurn, askFirst] = [askAs("card"), askAs("edited")];
const NO_EDITS: readonly RecordEdit[] = [];
const NO_NAMES: Names = new Map();
const NO_AVAILABILITY: Readonly<Record<string, FieldAvailability>> = {};
/** What to call each record these edits change. One not read yet goes by its kind and number. */
export function editedRecordLabels(
  edits: readonly RecordEdit[],
  schemas: readonly EntitySchema[] = [],
  records: readonly EntityRecord[] = [],
): readonly string[] {
  return recordLabels(
    schemas,
    edits.map((edit) => records.find((r) => isEditTo(edit, r)) ?? recordOf(edit)),
  );
}

const recordOf = (edit: RecordEdit, fields: Fields = {}): EntityRecord => ({
  schema_id: edit.schemaId,
  id: edit.entityId,
  fields,
});

/** Stands in for a preview that never came. */
const withoutPreview = (edit: RecordEdit, record = recordOf(edit)): PreviewRecord => ({
  schema_id: edit.schemaId,
  entity_id: edit.entityId,
  before: { record, names: {}, limits: {}, outcome: null },
  after: null,
  notes: [],
  error: null,
  edits: edit.fields,
});

interface Suggestion {
  readonly client: StudioClient | undefined;
  readonly projectId: string;
  readonly proposalId: string;
  /** What the person changed, shared with every other card for it. */
  readonly adjustments: AdjustmentStore;
  /** What it is for, when that is known before its record is read. */
  readonly subject: string | undefined;
  /** The version it was made for. */
  readonly rev: number;
  readonly suggested: readonly RecordEdit[];
  readonly schemas: readonly EntitySchema[] | undefined;
  /** False once it can no longer be edited. */
  readonly open: boolean;
  /** True once it was saved as the agent suggested it, whatever was still edited on this card. */
  readonly asSuggested: boolean;
}

/** A suggestion's records before and after, with what the person changed in it. */
export function useSuggestedRecords(suggestion: Suggestion): SuggestedRecords {
  const { client, projectId, rev, suggested, schemas, open, asSuggested } = suggestion;
  const { adjustments, proposalId } = suggestion;
  const [shared, change] = useAdjustments(adjustments, proposalId);
  const [savedChanges, setSavedChanges] = useState<Adjustments | null>(null);
  const [ownErrors, setRawErrors] = useState<ByRecord<string>>({});
  const rawRef = useRef<ByRecord<string>>({});
  const typedRef = useRef<Readonly<Record<string, string>>>({});
  const [card] = useState(() => ({}));
  const tellHalfTyped = () => {
    let errors = rawRef.current;
    for (const [key, field] of Object.entries(typedRef.current)) {
      if (!errors[key]?.[field]) errors = setField(errors, key, field, "Half typed");
    }
    const isAny = Object.values(errors).some((own) => Object.keys(own).length > 0);
    adjustments.setHalfTyped(card, isAny ? { id: proposalId, errors } : null);
  };
  useEffect(() => () => adjustments.setHalfTyped(card, null), [adjustments, card]);
  const changes = asSuggested ? NO_ADJUSTMENTS : (savedChanges ?? shared);
  const rawErrors = asSuggested ? {} : ownErrors;
  const schemaOf = (edit: RecordEdit) => schemas?.find((s) => s.id === edit.schemaId);
  const isReadOnly = (edit: RecordEdit, name: string) =>
    schemaOf(edit)?.fields.find((f) => f.name === name)?.constraints.readonly === true;

  const asked = adjustedEdits(suggested, changes, schemas);
  const ask = changes === NO_ADJUSTMENTS ? askInTurn : askFirst;
  const preview = usePreview(client, projectId, rev, asked, undefined, schemas, ask);
  const lists = suggested.flatMap(
    (edit) => schemaOf(edit)?.fields.flatMap((f) => f.display?.names ?? []) ?? [],
  );
  const names = useNames(client, projectId, rev, lists);
  const isFailed = preview.status === "failed";
  const neverShown = isFailed && preview.last === null;
  const read = useEditedRecords(client, projectId, rev, neverShown ? suggested : NO_EDITS);
  const previews = latestRecords(preview);
  const shown = asked.map(
    (edit, i) =>
      previews[i] ??
      withoutPreview(
        edit,
        read.find((r) => isEditTo(edit, r)),
      ),
  );
  const labels = editedRecordLabels(
    suggested,
    schemas,
    shown.map(({ before }) => before.record),
  );
  const hasAny = (all: ByRecord<unknown>) =>
    Object.values(all).some((own) => Object.keys(own).length > 0);
  const edited = hasAny(changes);

  const records = suggested.map((edit, i): SuggestedRecord => {
    const key = recordKey(edit);
    const schema = schemaOf(edit);
    const now = shown[i] ?? withoutPreview(edit);
    const { record, limits } = now.before;
    const values = { ...record.fields, ...asked[i]?.fields };
    const differs = (name: string, value?: FieldValue) =>
      !fieldValuesEqual(record.fields[name], value);
    const isKept = (name: string) => isFailed || isStillThere(now, name);

    const changing = Object.entries(edit.fields).filter(([name, value]) => differs(name, value));
    const listed = new Set([
      ...changing.flatMap(([name]) => (isReadOnly(edit, name) ? [] : name)),
      ...Object.keys(changes[key] ?? {}),
      ...(open ? now.notes.map(({ field }) => field) : []),
    ]);
    const readOnlyChanges = changing.flatMap(([name, value]) => {
      const field = schema?.fields.find((f) => f.name === name);
      if (!field || !isReadOnly(edit, name)) return [];
      const list = namesFor(field, names, now.after ? [now.before, now.after] : [now.before]);
      const [before, after] = [record.fields[name], value].map((v) => shownValue(v, list, field));
      return [{ label: field.label, before: before ?? "", after: after ?? "" }];
    });

    const liveAvailability =
      !isFailed && now.after !== null
        ? (now.after.availability ?? NO_AVAILABILITY)
        : now.before.availability;
    const fields =
      schema?.fields.filter(
        (f) =>
          Object.hasOwn(values, f.name) ||
          Object.hasOwn(liveAvailability ?? NO_AVAILABILITY, f.name),
      ) ?? [];
    const draft = { baseline: record.fields, values, dirtyFields: listed };
    const invalid = schema
      ? validateDraft(
          { ...schema, fields },
          draft,
          limits,
          liveAvailability,
          now.before.member_capabilities,
        )
      : {};
    const errors = Object.entries({ ...invalid, ...rawErrors[key] }).filter(([n]) => isKept(n));
    const changed = [...listed].filter((name) => isKept(name) && differs(name, values[name]));
    return {
      key,
      edit,
      schema,
      name: recordLabel(schema, record),
      label: labels[i] ?? key,
      preview: now,
      values,
      errors: open ? Object.fromEntries(errors) : {},
      listed,
      changeCount: changed.length + (edited ? 0 : readOnlyChanges.length),
      readOnlyChanges,
    };
  });

  const reasonFor = ({ preview: { error }, errors, schema }: SuggestedRecord) => {
    if (error !== null && !isFailed) return error;
    const [name, reason] = Object.entries(errors)[0] ?? [];
    const field = schema?.fields.find((f) => f.name === name);
    return field ? `${field.label}: ${reason}` : null;
  };
  const reasons = records.flatMap((record) => {
    const reason = reasonFor(record);
    return reason === null ? [] : `${record.label}: ${reason}`;
  });
  const others = reasons.length - 1;
  const alsoRefused = `${others} other ${others === 1 ? "record" : "records"} can't be saved either`;
  const refusal = [...reasons.slice(0, 1), ...(others > 0 ? [alsoRefused] : [])].join(". ");

  const dropRawErrors = (key: string, fields: readonly string[]) => {
    if (fields.length === 0) return;
    let next = rawRef.current;
    for (const f of fields) next = setField(next, key, f, undefined);
    const typedField = typedRef.current[key];
    const dropTyped = typedField !== undefined && fields.includes(typedField);
    if (next === rawRef.current && !dropTyped) return;
    if (dropTyped) {
      const { [key]: _, ...rest } = typedRef.current;
      typedRef.current = rest;
    }
    rawRef.current = next;
    setRawErrors(next);
    tellHalfTyped();
  };

  return {
    records,
    names: names ?? NO_NAMES,
    pictures: { client, projectId, rev },
    loading: preview.status === "loading" || names === null,
    updating: preview.status !== "loading" && preview.updating,
    failed: isFailed ? preview.message : null,
    refused: isFailed && preview.refused ? preview.message : refusal || null,
    edited,
    halfTyped: hasAny(rawErrors),
    editsToSave: (isFailed
      ? asked
      : suggested.map((edit, i) => ({ ...edit, fields: shown[i]?.edits ?? {} }))
    ).filter(({ fields }) => Object.keys(fields).length > 0),
    onChange: ({ key, edit, label, schema, values, preview: { before } }, field, value) => {
      const old = isReplacementMemberField(schema, values, field)
        ? undefined
        : before.record.fields[field];
      const name = suggestion.subject ?? label;
      const clearFields = [
        ...dependentFieldsToClear(before.availability, field, value, before.record.fields, schema),
        ...cleanMemberEditsOnOrderChange(schema, field, values[field], value),
      ];
      change(
        proposalId,
        (all) => {
          let next = adjustField(all, edit, field, value, old);
          for (const dep of clearFields) next = clearAdjustmentField(next, edit, dep);
          return next;
        },
        name,
      );
      dropRawErrors(key, clearFields);
    },
    onClearField: ({ key, edit, label, schema, values, preview: { before } }, field) => {
      const old = before.record.fields[field];
      const name = suggestion.subject ?? label;
      const clearFields = [
        field,
        ...dependentFieldsToClear(before.availability, field, old, before.record.fields, schema),
        ...cleanMemberEditsOnOrderChange(schema, field, values[field], old),
      ];
      change(
        proposalId,
        (all) => {
          let next = all;
          for (const dep of clearFields) next = clearAdjustmentField(next, edit, dep);
          return next;
        },
        name,
      );
      dropRawErrors(key, clearFields);
    },
    onRawError: ({ key }, field, error) => {
      const next = setField(rawRef.current, key, field, error ?? undefined);
      rawRef.current = next;
      setRawErrors(next);
      tellHalfTyped();
    },
    onHalfTyped: ({ key }, field) => {
      const { [key]: _, ...rest } = typedRef.current;
      typedRef.current = field === null ? rest : { ...rest, [key]: field };
      tellHalfTyped();
    },
    changes,
    onSaved: () => setSavedChanges(changes),
  };
}
