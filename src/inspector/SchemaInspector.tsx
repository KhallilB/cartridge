import { Badge, Button, Callout } from "@kb.ui/react";
import { type FormEvent, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import type { SchemeId } from "../ui/schemes";
import { FIELD_RENDERERS } from "./fieldRenderers";
import "./inspector.css";
import {
  type EntityRecord,
  type FieldValue,
  buildProposalOps,
  createDraft,
  defaultFieldValue,
  discardDraft,
  resolveEditCapability,
  updateDraftField,
  validateDraft,
} from "./model";

export interface SchemaInspectorProps {
  readonly projectId: string;
  readonly rev: number;
  readonly schema: EntitySchema;
  readonly record: EntityRecord;
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly client?: StudioClient;
  readonly scheme?: SchemeId;
  readonly onCommitted?: () => void;
  readonly onReload?: () => void;
}

type SaveState =
  | { readonly kind: "idle" | "saving" }
  | { readonly kind: "saved"; readonly count: number }
  | { readonly kind: "conflict" | "error"; readonly title: string; readonly message: string };

let seq = 1;
const nextId = (prefix: string) => `${prefix}-${Date.now()}-${seq++}`;

export function SchemaInspector(props: SchemaInspectorProps) {
  const { projectId, rev, schema, record, capabilities, client, scheme, onCommitted, onReload } =
    props;
  const idKey = `${projectId}:${schema.id}:${record.id}:${rev}`;
  const [prevKey, setPrevKey] = useState(idKey);
  const [draft, setDraft] = useState(() => createDraft(record));
  const [rawErrors, setRawErrors] = useState<Readonly<Record<string, string>>>({});
  const [saveState, setSaveState] = useState<SaveState>({ kind: "idle" });

  // Reset local draft synchronously on entity/revision change without useEffect mirroring.
  if (prevKey !== idKey) {
    setPrevKey(idKey);
    setDraft(createDraft(record));
    setRawErrors({});
    setSaveState({ kind: "idle" });
  }

  const editCap = resolveEditCapability(capabilities);
  const modelErrors = validateDraft(schema, draft);
  const hasErrors = Object.keys(modelErrors).length > 0 || Object.keys(rawErrors).length > 0;
  const dirtyCount = draft.dirtyFields.size;
  const saving = saveState.kind === "saving";

  const onFieldChange = (name: string, next: FieldValue) => {
    if (!editCap.editable) return;
    setDraft((prev) => updateDraftField(prev, name, next));
    if (saveState.kind === "saved") setSaveState({ kind: "idle" });
  };

  const onRawError = (name: string, err: string | null) =>
    setRawErrors((prev) => {
      if (err === null) {
        const { [name]: _, ...rest } = prev;
        return name in prev ? rest : prev;
      }
      return prev[name] === err ? prev : { ...prev, [name]: err };
    });

  const handleSave = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const ops = buildProposalOps(schema, draft);
    if (!editCap.editable || !client || saving || hasErrors || ops.length === 0) return;

    setSaveState({ kind: "saving" });
    const id = nextId("prop");
    try {
      const res = await client.invokeCommand("changes_propose", {
        id,
        project_id: projectId,
        request_id: nextId("req"),
        expected_revision: rev,
        schema_id: schema.id,
        entity_id: record.id,
        ops,
      });
      const proposalId =
        typeof res === "object" &&
        res !== null &&
        "id" in res &&
        typeof res.id === "string" &&
        res.id.trim()
          ? res.id
          : id;
      await client.invokeCommand("changes_commit", {
        project_id: projectId,
        proposal_id: proposalId,
      });
      setDraft({ baseline: draft.values, values: { ...draft.values }, dirtyFields: new Set() });
      setSaveState({ kind: "saved", count: ops.length });
      onCommitted?.();
    } catch (err) {
      const { code, message } = parseErrorPayload(err);
      setSaveState(
        code === "REVISION_CONFLICT"
          ? { kind: "conflict", title: "Revision conflict", message }
          : { kind: "error", title: `Save failed (${code})`, message },
      );
    }
  };

  return (
    <form className="crt-inspector" onSubmit={handleSave} aria-label={`${schema.label} inspector`}>
      <header className="crt-inspector-bar">
        <div>
          <h2 className="wb-selection-heading crt-voice-names">{schema.label}</h2>
          <span className="wb-palette-meta crt-voice-counts">{`${schema.id}#${record.id} · r${rev}`}</span>
        </div>
        {dirtyCount > 0 ? (
          <Badge tone="info" appearance="chip" mono preserveCase>
            {dirtyCount} unsaved
          </Badge>
        ) : null}
      </header>

      {!editCap.editable ? (
        <Callout tone="warning" title="Read-only" icon="LOCK" live>
          {editCap.reason}
        </Callout>
      ) : null}

      {saveState.kind === "conflict" || saveState.kind === "error" ? (
        <Callout
          tone={saveState.kind === "conflict" ? "warning" : "danger"}
          role="alert"
          title={saveState.title}
          icon={saveState.kind === "conflict" ? "WARN" : "ERR"}
          actions={
            saveState.kind === "conflict" && onReload ? (
              <Button type="button" variant="secondary" size="sm" onClick={onReload}>
                Reload
              </Button>
            ) : undefined
          }
        >
          {saveState.message}
        </Callout>
      ) : saveState.kind === "saved" ? (
        <Callout tone="success" title="Revision committed" icon="OK" live>
          Saved {saveState.count} {saveState.count === 1 ? "field" : "fields"}.
        </Callout>
      ) : null}

      <div className="crt-inspector-fields">
        {schema.fields.map((field) => (
          <div key={field.name}>
            {FIELD_RENDERERS[field.field_type.kind]({
              field,
              value: draft.values[field.name] ?? defaultFieldValue(field),
              error: rawErrors[field.name] ?? modelErrors[field.name],
              readOnly: !editCap.editable,
              onChange: (next) => onFieldChange(field.name, next),
              onRawError,
              scheme,
            })}
          </div>
        ))}
      </div>

      <div className="crt-inspector-bar crt-inspector-foot">
        <span className="wb-palette-meta crt-voice-counts">
          {dirtyCount > 0 ? `${dirtyCount} pending` : "No unsaved edits"}
        </span>
        <div className="crt-inspector-buttons">
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={!editCap.editable || dirtyCount === 0 || saving}
            onClick={() => {
              setDraft((prev) => discardDraft(prev));
              setRawErrors({});
              setSaveState({ kind: "idle" });
            }}
          >
            Discard
          </Button>
          <Button
            type="submit"
            variant="primary"
            size="sm"
            loading={saving}
            disabled={!editCap.editable || !client || dirtyCount === 0 || hasErrors || saving}
          >
            Save
          </Button>
        </div>
      </div>
    </form>
  );
}
