import { Badge, Button } from "@kb.ui/react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { ProposalReviewBar } from "../approvals/ProposalReviewBar";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { CapabilityDescriptor, EntitySchema, ProposalSummary } from "../ipc/types";
import { ValueRows, type ValueRowsProps } from "../outcome/ValueRows";
import { ActionTooltip } from "../ui/ActionTooltip";
import { SlimAlert } from "../ui/SlimAlert";
import type { SchemeId } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import "./inspector.css";
import {
  type EntityRecord,
  type FieldValue,
  buildChangedFields,
  buildEntityProposePayload,
  createDraft,
  discardDraft,
  fieldValuesEqual,
  resolveEditCapability,
  updateDraftField,
  validateDraft,
} from "./model";

export interface InspectorNotice {
  readonly title: string;
  readonly description: string;
  readonly type: "success";
}

const NO_NAMES: ValueRowsProps["names"] = new Map();

export interface SchemaInspectorProps {
  readonly projectId: string;
  readonly rev: number;
  readonly refreshing?: boolean;
  readonly schema: EntitySchema;
  /** Every kind, for suggestions that change other records too. */
  readonly schemas?: readonly EntitySchema[];
  readonly record: EntityRecord;
  /** Limits this record adds to its schema's. */
  readonly limits?: ValueRowsProps["limits"];
  readonly names?: ValueRowsProps["names"];
  /** The record's own name; its kind is shown when this is missing. */
  readonly title?: string;
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly client?: StudioClient;
  readonly scheme?: SchemeId;
  readonly proposals?: readonly ProposalSummary[];
  readonly agentFocus?: AgentFocus | null;
  readonly followAgent?: boolean;
  readonly nowMs?: number;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  /** Wraps an approval here, since the new revision resets this draft. */
  readonly onBeforeCommit?: (run: () => void) => void;
  readonly onReload?: () => void;
  readonly onNotify?: (notice: InspectorNotice) => void;
  /** Reports whether leaving this entity would lose edits. */
  readonly onUnsavedChange?: (unsaved: boolean) => void;
}

type SaveState =
  | { readonly kind: "idle" | "saving" }
  | { readonly kind: "conflict" | "error"; readonly title: string; readonly message: string };

let seq = 1;

export function SchemaInspector(p: SchemaInspectorProps) {
  const idKey = `${p.projectId}:${p.schema.id}:${p.record.id}:${p.rev}`;
  const [prevKey, setPrevKey] = useState(idKey);
  const [draft, setDraft] = useState(() => createDraft(p.record));
  const [rawErrs, setRawErrs] = useState<Readonly<Record<string, string>>>({});
  const [saveState, setSaveState] = useState<SaveState>({ kind: "idle" });
  const [discardEpoch, setDiscardEpoch] = useState(0);
  const [pointed, setPointed] = useState<string | null>(null);
  const formRef = useRef<HTMLFormElement>(null);
  const statusRef = useRef<HTMLOutputElement>(null);
  const { limits = {}, names = NO_NAMES } = p;
  const isAgentFocused =
    p.agentFocus?.schemaId === p.schema.id && p.agentFocus?.entityId === p.record.id;
  const focusSeq = p.agentFocus?.seq ?? 0;

  useEffect(() => {
    if (p.followAgent && isAgentFocused && focusSeq > 0)
      formRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [p.followAgent, isAgentFocused, focusSeq]);

  // Reset local draft synchronously on entity/revision change without useEffect mirroring.
  if (prevKey !== idKey) {
    setPrevKey(idKey);
    setDraft(createDraft(p.record));
    setRawErrs({});
    setDiscardEpoch((n) => n + 1);
    setSaveState({ kind: "idle" });
  }

  const activeFields = p.schema.fields.filter((f) => Object.hasOwn(draft.baseline, f.name));
  const activeSchema: EntitySchema = { ...p.schema, fields: activeFields };
  const editCap = resolveEditCapability(p.capabilities);
  const modelErrs = validateDraft(activeSchema, draft, limits);
  const hasRawErrs = Object.keys(rawErrs).length > 0;
  const hasErrs = Object.keys(modelErrs).length > 0 || hasRawErrs;
  const changes = new Set([...draft.dirtyFields, ...Object.keys(rawErrs)]).size;
  const saving = saveState.kind === "saving";
  const locked = saving || p.refreshing === true;
  const { onUnsavedChange } = p;
  const unsaved = changes > 0;
  const canDecide = unsaved || saving;

  useEffect(() => {
    onUnsavedChange?.(unsaved);
    return () => onUnsavedChange?.(false);
  }, [onUnsavedChange, unsaved]);

  // Discard and Save go away once pressed, which would drop keyboard focus out of the panel.
  useEffect(() => {
    if (!canDecide) return;
    return () => {
      if (document.activeElement === document.body)
        statusRef.current?.focus({ preventScroll: true });
    };
  }, [canDecide]);

  const onFieldChange = (name: string, next: FieldValue) => {
    if (!editCap.editable || locked) return;
    setDraft((prev) => updateDraftField(prev, name, next));
  };

  const onRawError = (name: string, err: string | null) =>
    setRawErrs((prev) => {
      if (err === null) {
        if (!(name in prev)) return prev;
        const next = { ...prev };
        delete next[name];
        return next;
      }
      return prev[name] === err ? prev : { ...prev, [name]: err };
    });

  const handleSave = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const fields = buildChangedFields(activeSchema, draft);
    const count = Object.keys(fields).length;
    if (!editCap.editable || !p.client || locked || hasErrs || count === 0) return;

    setSaveState({ kind: "saving" });
    const reqId = `req-${Date.now()}-${seq++}`;
    try {
      const res = await p.client.invokeCommand(
        "entity_propose",
        buildEntityProposePayload(p.projectId, reqId, p.rev, p.schema.id, p.record.id, fields),
      );
      const pid =
        typeof res === "object" && res !== null && "id" in res && typeof res.id === "string"
          ? res.id.trim()
          : "";
      if (!pid) throw { code: "INVALID_RESPONSE", message: "The edit came back without an ID" };
      const commitRes = await p.client.invokeCommand("changes_commit", {
        project_id: p.projectId,
        proposal_id: pid,
      });
      const nextRev =
        typeof commitRes === "object" &&
        commitRes !== null &&
        "rev" in commitRes &&
        typeof commitRes.rev === "number"
          ? commitRes.rev
          : p.rev + 1;
      setDraft((prev) => {
        const baseline = { ...prev.baseline, ...fields };
        const dirtyFields = new Set(
          Object.entries(prev.values)
            .filter(([k, v]) => !fieldValuesEqual(baseline[k], v))
            .map(([k]) => k),
        );
        return { baseline, values: prev.values, dirtyFields };
      });
      // Keep inputs locked through async post-commit refresh so edits are never lost on reload.
      await p.onCommitted?.(nextRev);
      setSaveState({ kind: "idle" });
      p.onNotify?.({
        title: `Saved as ${formatVersionLabel(nextRev)}`,
        description: `Changed ${count} ${count === 1 ? "field" : "fields"}.`,
        type: "success",
      });
    } catch (err) {
      const { code, message } = parseErrorPayload(err);
      setSaveState(
        code === "REVISION_CONFLICT"
          ? { kind: "conflict", title: "The game changed while you were editing.", message }
          : { kind: "error", title: "Not saved.", message },
      );
    }
  };

  const notice =
    saveState.kind === "conflict" || saveState.kind === "error" ? (
      <SlimAlert
        tone="danger"
        title={saveState.title}
        actions={
          saveState.kind === "conflict" && p.onReload ? (
            <Button type="button" variant="secondary" size="sm" onClick={p.onReload}>
              Reload
            </Button>
          ) : undefined
        }
      >
        {saveState.message}
      </SlimAlert>
    ) : null;

  return (
    <form
      ref={formRef}
      className="crt-inspector"
      // The browser would refuse a value that was already past its limit; validateDraft allows it.
      noValidate
      onSubmit={handleSave}
      aria-label={`${p.schema.label} record`}
      aria-busy={p.refreshing || undefined}
      data-agent-focused={isAgentFocused ? "true" : undefined}
    >
      <header className="crt-inspector-bar">
        <div>
          <h3 className="wb-selection-heading crt-voice-names">{p.title ?? p.schema.label}</h3>
          <span className="wb-palette-meta crt-voice-counts">
            {`${p.schema.label} ${p.record.id} · ${formatVersionLabel(p.rev)}`}
          </span>
        </div>
        {isAgentFocused && (
          <ActionTooltip label="The agent is working here" detail={p.agentFocus?.summary}>
            <Badge
              tone="info"
              appearance="chip"
              mono
              preserveCase
              className="crt-arrive"
              aria-description={p.agentFocus?.summary || undefined}
              tabIndex={0}
            >
              Agent
            </Badge>
          </ActionTooltip>
        )}
      </header>
      {!editCap.editable && (
        <SlimAlert tone="warning" title="Read only.">
          {editCap.reason}
        </SlimAlert>
      )}
      {notice}
      {p.proposals?.length ? (
        <ProposalReviewBar
          projectId={p.projectId}
          headRev={p.rev}
          schema={p.schema}
          schemas={p.schemas}
          record={p.record}
          subject={p.title}
          proposals={p.proposals}
          client={p.client}
          scheme={p.scheme}
          nowMs={p.nowMs}
          onCommitted={p.onCommitted}
          onBeforeApprove={p.onBeforeCommit}
          onRejected={() => p.onReload?.()}
        />
      ) : null}
      <ValueRows
        schema={activeSchema}
        base={draft.baseline}
        values={draft.values}
        limits={limits}
        names={names}
        memberTitles={[]}
        notes={[]}
        errors={{ ...modelErrs, ...rawErrs }}
        source="you"
        locked={!editCap.editable || locked}
        pointed={pointed}
        onPoint={setPointed}
        onChange={onFieldChange}
        onRawError={onRawError}
        epoch={discardEpoch}
      />
      {(editCap.editable || p.refreshing) && (
        <div className="crt-inspector-bar crt-inspector-foot">
          <output ref={statusRef} tabIndex={-1} className="wb-palette-meta">
            {p.refreshing
              ? "Updating record…"
              : unsaved
                ? `${changes} ${changes === 1 ? "change" : "changes"}, not saved`
                : "No changes"}
          </output>
          {canDecide && (
            <div className="crt-inspector-buttons">
              <ActionTooltip label="Discard unsaved changes">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={locked}
                  onClick={() => {
                    setDraft((prev) => discardDraft(prev));
                    setRawErrs({});
                    setDiscardEpoch((n) => n + 1);
                    setSaveState({ kind: "idle" });
                  }}
                >
                  Discard
                </Button>
              </ActionTooltip>
              <ActionTooltip label="Save changes">
                <Button
                  type="submit"
                  variant="primary"
                  size="sm"
                  loading={saving}
                  disabled={!p.client || hasErrs || locked}
                >
                  Save
                </Button>
              </ActionTooltip>
            </div>
          )}
        </div>
      )}
    </form>
  );
}
