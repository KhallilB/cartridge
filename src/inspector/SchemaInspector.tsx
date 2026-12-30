import { Badge, Button } from "@kb.ui/react";
import { type FormEvent, useEffect, useMemo, useRef, useState } from "react";
import { ProposalReviewBar } from "../approvals/ProposalReviewBar";
import type { AdjustmentStore } from "../approvals/adjustments";
import type { AgentFocus } from "../approvals/model";
import { commitEdit, revisionOf, stageEdits } from "../approvals/versionActions";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type {
  CapabilityDescriptor,
  EntitySchema,
  FieldAvailability,
  ProposalSummary,
} from "../ipc/types";
import { RecordChange } from "../outcome/RecordChange";
import { type ValueRowsProps, hasRow } from "../outcome/ValueRows";
import {
  type Outcome,
  type PreviewRecord,
  type RecordRef,
  type RecordView,
  isStillThere,
  namesFor,
} from "../outcome/model";
import { scrollPaneTo } from "../outcome/showRow";
import { latestRecords, usePreview } from "../outcome/usePreview";
import { ActionTooltip } from "../ui/ActionTooltip";
import { SlimAlert } from "../ui/SlimAlert";
import { useMakeRoom } from "../ui/useMakeRoom";
import { formatVersionLabel } from "../ui/versionLabel";
import { DeleteRecord } from "./RecordActions";
import { RefSourceContext, isLinkField, refsIn, useRefSource } from "./RefSource";
import { SaveFooter } from "./SaveFooter";
import { deleteWords, recordAction, updateWords } from "./reconcile";
import { type RestoredDraft, type ReturnFrame, rebaseRestoredDraft } from "./returnStack";
import { type MadeSuggestion, type OnSending, ProblemNotice, useSuggest } from "./useSuggest";
import type { EditGuard } from "./useUnsavedEdits";
import "./inspector.css";
import {
  type EntityRecord,
  type FieldValue,
  type RecordDetail,
  buildChangedFields,
  cleanMemberEditsOnOrderChange,
  clearDraftField,
  createDraft,
  dependentFieldsToClear,
  discardDraft,
  fieldValuesEqual,
  resolveEditCapability,
  updateDraftField,
  validateDraft,
} from "./model";

export interface InspectorNotice {
  readonly title: string;
  readonly description: string;
  readonly type: "success" | "info";
}

/** What slides when a suggestion comes or goes. The footer stays at the pane's edge. */
const PARTS = ":scope > :not(.crt-inspector-foot)";
const NO_NAMES: ValueRowsProps["names"] = new Map();
const NO_AVAILABILITY: Readonly<Record<string, FieldAvailability>> = {};
const SUGGEST = { label: "Suggest changes", detail: "Suggest these changes for you to approve" };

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
  readonly availability?: RecordDetail["availability"];
  readonly derived?: RecordDetail["derived"];
  readonly names?: ValueRowsProps["names"];
  /** What this record calls the values it holds. */
  readonly ownNames?: RecordDetail["names"];
  /** What the record looks like in the game, as it is saved. */
  readonly outcome?: Outcome | null;
  /** Other records that change along with this one. */
  readonly shared?: RecordView["shared"];
  readonly memberCapabilities?: RecordView["member_capabilities"];
  /** The record's own name; its kind is shown when this is missing. */
  readonly title?: string;
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly client?: StudioClient;
  readonly proposals?: readonly ProposalSummary[];
  readonly adjustments?: AdjustmentStore;
  readonly agentFocus?: AgentFocus | null;
  readonly followAgent?: boolean;
  /** Asked before the agent moves this pane; it may when this is missing. */
  readonly canFollow?: () => boolean;
  readonly nowMs?: number;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  /** Wraps every save here, since a new version resets other edits. */
  readonly onBeforeCommit?: EditGuard["onBeforeCommit"];
  readonly onReload?: () => void | Promise<void>;
  /** Missing where the game's maps can't be shown. */
  readonly onShowOnMap?: ((mapId: string, record: RecordRef) => void) | undefined;
  /** Shown when jumped here from another record; restores the caller's unsaved edits. */
  readonly backTarget?: { readonly label: string; readonly hasUnsaved?: boolean } | null;
  readonly onBack?: () => void;
  readonly restoredDraft?: RestoredDraft | null;
  readonly onJumpRecord?: (
    target: RecordRef,
    frame: ReturnFrame,
    targetLabel?: string,
    hasUnstashedText?: boolean,
  ) => void;
  readonly onNotify?: (notice: InspectorNotice) => void;
  /** A change to a link, or a delete, waits for approval as a suggestion. */
  readonly onSuggested?: (made: MadeSuggestion) => void;
  readonly onSending?: OnSending;
  /** Reports whether leaving this record would lose its own edits, or half-typed text on a suggestion. */
  readonly onUnsavedChange?: EditGuard["onUnsavedChange"];
}

type SaveState =
  /** `waiting` lasts until After has caught up with the edits. */
  | { readonly kind: "idle" | "waiting" | "saving" }
  | { readonly kind: "conflict" | "error"; readonly title: string; readonly message: string };

const DRAFT = "draft";
const CONFLICT = "Reload to see the latest version, then make your change again.";
/** Cap rendered reverse-usage buttons; `shared.text` still carries the full reach count. */
const MAX_SHARED_LINKS = 24;

export function SchemaInspector(p: SchemaInspectorProps) {
  const idKey = `${p.projectId}:${p.schema.id}:${p.record.id}:${p.rev}`;
  const activeRestored =
    p.restoredDraft &&
    p.restoredDraft.schema_id === p.schema.id &&
    p.restoredDraft.entity_id === p.record.id
      ? p.restoredDraft
      : null;
  const [prevKey, setPrevKey] = useState(idKey);
  const [restoredToken, setRestoredToken] = useState<number | null>(activeRestored?.token ?? null);
  const [draft, setDraft] = useState(() =>
    activeRestored
      ? rebaseRestoredDraft(p.record, activeRestored, p.availability, p.schema)
      : createDraft(p.record),
  );
  const [rawErrs, setRawErrs] = useState<Readonly<Record<string, string>>>({});
  const [saveState, setSaveState] = useState<SaveState>({ kind: "idle" });
  const [discardEpoch, setDiscardEpoch] = useState(0);
  /** Saved, but not in the record shown until the new version is read. */
  const [savedFields, setSavedFields] = useState<EntityRecord["fields"]>({});
  const [savedAt, setSavedAt] = useState<number>();
  const formRef = useRef<HTMLFormElement>(null);
  useMakeRoom(formRef, PARTS);
  const statusRef = useRef<HTMLOutputElement>(null);
  const { limits = {}, names = NO_NAMES, followAgent, canFollow } = p;
  const isAgentFocused =
    p.agentFocus?.schemaId === p.schema.id && p.agentFocus?.entityId === p.record.id;
  const focusSeq = p.agentFocus?.seq ?? 0;

  useEffect(() => {
    if (!followAgent || !isAgentFocused || focusSeq === 0 || !formRef.current) return;
    if (canFollow?.() ?? true) scrollPaneTo(formRef.current);
  }, [followAgent, canFollow, isAgentFocused, focusSeq]);

  // Reset local draft synchronously on entity/revision change or a fresh return-stack restore.
  const tokenChanged = activeRestored !== null && activeRestored.token !== restoredToken;
  if (prevKey !== idKey || tokenChanged) {
    const entityChanged = prevKey !== idKey;
    setPrevKey(idKey);
    if (tokenChanged) setRestoredToken(activeRestored.token);
    setDraft(
      tokenChanged
        ? rebaseRestoredDraft(p.record, activeRestored, p.availability, p.schema)
        : createDraft(p.record),
    );
    setRawErrs({});
    setDiscardEpoch((n) => n + 1);
    setSaveState({ kind: "idle" });
    if (entityChanged && Object.keys(savedFields).length > 0) setSavedAt(p.rev);
    setSavedFields({});
  }

  const availability = p.availability ?? NO_AVAILABILITY;
  const editCap = resolveEditCapability(p.capabilities);
  const changedFields = buildChangedFields(p.schema, draft, availability);
  const schemas = useMemo(() => [p.schema], [p.schema]);
  const target = { schemaId: p.schema.id, entityId: p.record.id };
  const isLink = (name: string) => p.schema.fields.some((f) => f.name === name && isLinkField(f));
  const hasLinkChange = Object.keys(changedFields).some(isLink);
  // A preview shows values, not links, which are checked when they are suggested.
  const edited = Object.fromEntries(
    Object.entries({ ...savedFields, ...changedFields }).filter(([name]) => !isLink(name)),
  );
  const preview = usePreview(
    p.client,
    p.projectId,
    p.rev,
    Object.keys(edited).length > 0 ? [{ ...target, fields: edited }] : [],
    undefined,
    schemas,
  );
  const [answer] = latestRecords(preview);
  const shown: PreviewRecord = answer ?? {
    schema_id: p.schema.id,
    entity_id: p.record.id,
    before: {
      record: p.record,
      names: p.ownNames ?? {},
      limits,
      ...(p.availability !== undefined ? { availability: p.availability } : {}),
      ...(p.derived !== undefined ? { derived: p.derived } : {}),
      outcome: p.outcome ?? null,
      shared: p.shared,
      ...(p.memberCapabilities !== undefined ? { member_capabilities: p.memberCapabilities } : {}),
    },
    after: null,
    notes: [],
    error: null,
    edits: {},
  };
  const liveAvailability =
    preview.status === "ready" && shown.after !== null
      ? (shown.after.availability ?? NO_AVAILABILITY)
      : (shown.before.availability ?? availability);
  const afterFields =
    preview.status === "ready" && shown.after !== null && shown.error === null
      ? shown.after.record.fields
      : null;
  const shownFields = p.schema.fields.filter(
    (f) =>
      Object.hasOwn(draft.baseline, f.name) ||
      Object.hasOwn(draft.values, f.name) ||
      Object.hasOwn(availability, f.name) ||
      Object.hasOwn(liveAvailability, f.name) ||
      (afterFields !== null && Object.hasOwn(afterFields, f.name)),
  );
  const shownSchema: EntitySchema = { ...p.schema, fields: shownFields };
  const updating = p.client !== undefined && (preview.status === "loading" || preview.updating);
  const refused = preview.status === "ready" && shown.error !== null;
  const isKept = (name: string) => preview.status === "failed" || isStillThere(shown, name);
  const liveMemberCapabilities = shown.before.member_capabilities ?? p.memberCapabilities;
  const errors = Object.fromEntries(
    Object.entries({
      ...validateDraft(shownSchema, draft, limits, liveAvailability, liveMemberCapabilities),
      ...rawErrs,
    }).filter(([name]) => isKept(name)),
  );
  const hasErrs = Object.keys(errors).length > 0 || refused;
  const allChanges = [...new Set([...draft.dirtyFields, ...Object.keys(rawErrs)])];
  // While a member is on its way back, its edits are the only ones left, and still count.
  const changes = allChanges.filter(isKept).length || allChanges.length;
  const links = useRefSource({
    client: p.client,
    projectId: p.projectId,
    rev: p.rev,
    refs: refsIn(p.schema.fields, draft.baseline, draft.values),
  });
  const title = p.title ?? p.schema.label;
  const reset = () => {
    setDraft((prev) => discardDraft(prev));
    setRawErrs({});
    setDiscardEpoch((n) => n + 1);
    setSaveState({ kind: "idle" });
  };
  const suggestTo = p.client ? { client: p.client, projectId: p.projectId, rev: p.rev } : null;
  const suggestion = useSuggest(
    suggestTo,
    idKey,
    (made) => {
      if (made.change.op !== "delete") reset();
      p.onSuggested?.(made);
    },
    p.onSending,
  );
  const problems = suggestion.problems(
    new Set(shownFields.filter((f) => hasRow(f, liveAvailability[f.name])).map((f) => f.name)),
  );
  const suggested = { schema_id: p.schema.id, id: p.record.id, kind: "entity" } as const;
  const deletion = recordAction(p.schema, p.capabilities, "delete");
  const saving =
    saveState.kind === "waiting" || saveState.kind === "saving" || suggestion.busy === "update";
  const locked = saving || suggestion.busy !== null || p.refreshing === true;
  const { onUnsavedChange, onBeforeCommit = (run: () => void) => run() } = p;
  const unsaved = changes > 0;

  useEffect(() => {
    onUnsavedChange?.(DRAFT, unsaved);
    return () => onUnsavedChange?.(DRAFT, false);
  }, [onUnsavedChange, unsaved]);

  const dropRawErrors = (fieldsToClear: readonly string[]) => {
    if (fieldsToClear.length === 0) return;
    setRawErrs((prev) => {
      let cleaned: Record<string, string> | null = null;
      for (const depName of fieldsToClear) {
        if (depName in prev) {
          cleaned ??= { ...prev };
          delete cleaned[depName];
        }
      }
      return cleaned ?? prev;
    });
  };

  const onFieldChange = (name: string, next: FieldValue) => {
    if (!editCap.editable || locked) return;
    const depClear = dependentFieldsToClear(availability, name, next, draft.baseline, p.schema);
    const memberClear = cleanMemberEditsOnOrderChange(p.schema, name, draft.values[name], next);
    setDraft((prev) => updateDraftField(prev, name, next, availability, p.schema));
    suggestion.clearField(name);
    dropRawErrors([...depClear, ...memberClear]);
  };

  const onClearField = (name: string) => {
    if (!editCap.editable || locked) return;
    const depClear = dependentFieldsToClear(
      availability,
      name,
      draft.baseline[name],
      draft.baseline,
      p.schema,
    );
    const memberClear = cleanMemberEditsOnOrderChange(
      p.schema,
      name,
      draft.values[name],
      draft.baseline[name],
    );
    setDraft((prev) => clearDraftField(prev, name, availability, p.schema));
    suggestion.clearField(name);
    dropRawErrors([name, ...depClear, ...memberClear]);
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

  const handleSubmit = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (!editCap.editable || !p.client || locked || hasErrs || changes === 0) return;
    suggestion.reset();
    // A suggestion makes no version yet, so no other edits can be lost.
    if (hasLinkChange) return setSaveState({ kind: "waiting" });
    onBeforeCommit(() => setSaveState({ kind: "waiting" }), DRAFT, statusRef);
  };

  const save = async (client: StudioClient, fields: EntityRecord["fields"]) => {
    setSaveState({ kind: "saving" });
    const count = Object.keys(fields).length;
    try {
      const res = await stageEdits(client, p.projectId, p.rev, [{ ...target, fields }]);
      const nextRev = revisionOf(await commitEdit(client, p.projectId, res), p.rev + 1);
      setSavedFields((prev) => ({ ...prev, ...fields }));
      setDraft((prev) => {
        const baseline = { ...prev.baseline, ...changedFields };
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
        description: `${count} ${count === 1 ? "change" : "changes"} to ${p.title ?? p.schema.label}.`,
        type: "success",
      });
    } catch (err) {
      const { code, message } = parseErrorPayload(err);
      setSaveState(
        code === "REVISION_CONFLICT"
          ? {
              kind: "conflict",
              title: "The game changed while you were editing.",
              message: CONFLICT,
            }
          : { kind: "error", title: "Not saved.", message },
      );
    }
  };

  // Only what After shows is saved. If it can't be shown at all, every edit is.
  useEffect(() => {
    if (saveState.kind !== "waiting" || updating) return;
    const values = preview.status === "ready" ? shown.edits : edited;
    if (!hasErrs && p.client && !hasLinkChange) return void save(p.client, values);
    setSaveState({ kind: "idle" });
    if (hasErrs || !p.client) return;
    // One suggestion holds the whole draft, so none of it is saved without the rest.
    const linked = Object.entries(changedFields).filter(([name]) => isLink(name));
    const fields = { ...values, ...Object.fromEntries(linked) };
    const views = shown.after ? [shown.before, shown.after] : [shown.before];
    const ref = updateWords(p.schema, title, fields, links, (f) => namesFor(f, names, views));
    void suggestion.suggest({ ...suggested, ref, op: "update", fields });
  });

  const { onShowOnMap, onJumpRecord } = p;
  const mapId = p.outcome?.place?.map.id;
  const linkableSchemas = useMemo(
    () => (p.schemas ? new Set(p.schemas.map((s) => s.id)) : undefined),
    [p.schemas],
  );
  const handleJump = onJumpRecord
    ? (targetRef: RecordRef, targetLabel?: string) => {
        onJumpRecord(
          targetRef,
          {
            schema_id: p.schema.id,
            entity_id: p.record.id,
            title: p.title ?? p.schema.label,
            rev: p.rev,
            draft,
          },
          targetLabel,
          Object.keys(rawErrs).length > 0,
        );
      }
    : undefined;

  const notice =
    saveState.kind === "conflict" || saveState.kind === "error" ? (
      <SlimAlert
        tone="danger"
        title={saveState.title}
        actions={
          saveState.kind === "conflict" && p.onReload ? (
            <Button type="button" variant="secondary" size="sm" onClick={() => void p.onReload?.()}>
              Reload
            </Button>
          ) : undefined
        }
      >
        {saveState.message}
      </SlimAlert>
    ) : problems.title !== undefined ? (
      <ProblemNotice
        problems={problems}
        conflict={CONFLICT}
        onReload={p.onReload && (() => void p.onReload?.())}
      />
    ) : null;

  return (
    <form
      ref={formRef}
      className="crt-inspector"
      // The browser would refuse a value that was already past its limit; validateDraft allows it.
      noValidate
      onSubmit={handleSubmit}
      aria-label={`${p.schema.label} record`}
      aria-busy={p.refreshing || undefined}
      data-agent-focused={isAgentFocused ? "true" : undefined}
    >
      {p.backTarget && p.onBack && (
        <div className="crt-inspector-return">
          <ActionTooltip
            label={
              p.backTarget.hasUnsaved
                ? `Return to ${p.backTarget.label} and restore unsaved edits`
                : `Return to ${p.backTarget.label}`
            }
          >
            <Button type="button" variant="secondary" size="sm" onClick={p.onBack}>
              <span aria-hidden="true">← </span>
              <span className="crt-one-line">Back to {p.backTarget.label}</span>
            </Button>
          </ActionTooltip>
        </div>
      )}
      <header className="crt-inspector-bar">
        <div>
          <h3 className="wb-selection-heading crt-voice-names">{p.title ?? p.schema.label}</h3>
          <span className="wb-palette-meta crt-voice-counts">
            {`${p.schema.label} ${p.record.id} · ${formatVersionLabel(p.rev)}`}
          </span>
        </div>
        {onShowOnMap && mapId !== undefined && (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            onClick={() => onShowOnMap(mapId, p.record)}
          >
            Show on map
          </Button>
        )}
        {deletion && p.client && (
          <DeleteRecord
            key={idKey}
            title={title}
            action={saving ? { reason: "Wait until your changes are saved" } : deletion}
            busy={suggestion.busy === "delete"}
            onDelete={() => {
              const ref = deleteWords(p.schema, title);
              setSaveState({ kind: "idle" });
              void suggestion.suggest({ ...suggested, ref, op: "delete" });
            }}
          />
        )}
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
        <SlimAlert tone="warning" title="Can't be changed.">
          {editCap.reason}
        </SlimAlert>
      )}
      {p.proposals?.length ? (
        <ProposalReviewBar
          projectId={p.projectId}
          headRev={p.rev}
          schema={p.schema}
          schemas={p.schemas}
          record={p.record}
          subject={p.title}
          proposals={p.proposals}
          adjustments={p.adjustments}
          client={p.client}
          nowMs={p.nowMs}
          onCommitted={p.onCommitted}
          onBeforeApprove={(id, run, after) => onBeforeCommit(run, id, statusRef, after)}
          onUnsavedChange={onUnsavedChange}
          focusAfter={statusRef}
          onRejected={() => p.onReload?.()}
        />
      ) : null}
      <RefSourceContext value={links}>
        <RecordChange
          schema={shownSchema}
          preview={shown}
          failed={preview.status === "failed" ? preview.message : null}
          updating={updating}
          values={draft.values}
          names={names}
          pictures={{ client: p.client, projectId: p.projectId, rev: p.rev }}
          errors={{ ...problems.fields, ...errors }}
          source="you"
          locked={!editCap.editable || locked}
          waiting={editCap.editable && locked}
          saved={false}
          savedAt={savedAt}
          onChange={onFieldChange}
          onClearField={onClearField}
          onRawError={onRawError}
          onJump={handleJump}
          linkableSchemas={linkableSchemas}
          others={
            handleJump
              ? (shared) => {
                  const filtered = shared.records.filter(
                    (ref) =>
                      !(ref.schema_id === p.schema.id && ref.id === p.record.id) &&
                      (!linkableSchemas || linkableSchemas.has(ref.schema_id)),
                  );
                  const visible = filtered.slice(0, MAX_SHARED_LINKS);
                  const remaining = filtered.length - visible.length;
                  return (
                    <>
                      {visible.map((ref) => {
                        const targetSchema = p.schemas?.find((s) => s.id === ref.schema_id);
                        const label = targetSchema
                          ? `${targetSchema.label} ${ref.id}`
                          : `${ref.schema_id} ${ref.id}`;
                        return (
                          <Button
                            key={`${ref.schema_id}:${ref.id}`}
                            type="button"
                            size="sm"
                            variant="ghost"
                            onClick={() => handleJump(ref, label)}
                          >
                            {label}
                          </Button>
                        );
                      })}
                      {remaining > 0 && <span className="crt-voice-counts">+{remaining} more</span>}
                    </>
                  );
                }
              : undefined
          }
          epoch={discardEpoch}
        />
      </RefSourceContext>
      {(editCap.editable || p.refreshing || notice) && (
        <SaveFooter
          notice={notice}
          changes={changes}
          refreshing={p.refreshing === true}
          saving={saving}
          locked={locked}
          canSave={p.client !== undefined && !hasErrs}
          statusRef={statusRef}
          action={hasLinkChange ? SUGGEST : undefined}
          onDiscard={() => {
            reset();
            suggestion.reset();
          }}
        />
      )}
    </form>
  );
}
