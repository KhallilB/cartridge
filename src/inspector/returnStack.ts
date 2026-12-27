import { type EntityRecord, type InspectorDraft, createDraft, updateDraftField } from "./model";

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
export function rebaseRestoredDraft(record: EntityRecord, restored: RestoredDraft): InspectorDraft {
  if (restored.schema_id !== record.schema_id || restored.entity_id !== record.id) {
    return createDraft(record);
  }
  let next = createDraft(record);
  for (const field of restored.draft.dirtyFields) {
    const value = restored.draft.values[field];
    if (value !== undefined && Object.hasOwn(record.fields, field)) {
      next = updateDraftField(next, field, value);
    }
  }
  return next;
}
