import type { EntitySchema, FieldAvailability } from "../ipc/types";
import {
  type EntityRecord,
  type InspectorDraft,
  createDraft,
  fieldValuesEqual,
  isReplacementMemberField,
  updateDraftField,
} from "./model";

export interface ReturnFrame {
  readonly schema_id: string;
  readonly entity_id: string;
  readonly title: string;
  readonly rev: number;
  readonly draft: InspectorDraft;
}

export interface RestoredDraft {
  readonly token: number;
  readonly schema_id: string;
  readonly entity_id: string;
  readonly rev: number;
  readonly draft: InspectorDraft;
}

/** Re-applies stashed dirty field edits onto a freshly loaded record baseline. */
export function rebaseRestoredDraft(
  record: EntityRecord,
  restored: RestoredDraft,
  availability: Readonly<Record<string, FieldAvailability>> = {},
  schema?: EntitySchema,
): InspectorDraft {
  if (restored.schema_id !== record.schema_id || restored.entity_id !== record.id) {
    return createDraft(record);
  }
  let next = createDraft(record);
  const orderField = schema?.members?.order_field;
  // Apply order_field first so replacement sentinel slots are known before slot edits.
  const ordered = [...restored.draft.dirtyFields].sort((a, b) =>
    a === orderField ? -1 : b === orderField ? 1 : 0,
  );
  for (const field of ordered) {
    const value = restored.draft.values[field];
    if (value === undefined) continue;
    const avail = availability[field];
    const enabledByAction =
      avail?.state === "can_be_stored" &&
      avail.enable_action != null &&
      fieldValuesEqual(restored.draft.values[avail.enable_action.field], avail.enable_action.value);
    const addedMemberField = isReplacementMemberField(schema, next.values, field);
    if (Object.hasOwn(record.fields, field) || enabledByAction || addedMemberField) {
      next = updateDraftField(next, field, value, availability, schema);
    }
  }
  return next;
}
