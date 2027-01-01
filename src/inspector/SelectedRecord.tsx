import { Button } from "@kb.ui/react";
import { useCallback, useEffect, useRef, useState } from "react";
import type { AdjustmentStore } from "../approvals/adjustments";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema, RecordRef } from "../ipc/types";
import type { RecordView } from "../outcome/model";
import { type Names, useNames } from "../outcome/useNames";
import type { ConnectionState } from "../state/studioStore";
import { ActionTooltip } from "../ui/ActionTooltip";
import { SlimAlert } from "../ui/SlimAlert";
import { searchRecords } from "./RefSource";
import {
  type InspectorNotice,
  SchemaInspector,
  type SchemaInspectorProps,
} from "./SchemaInspector";
import { recordLabel } from "./model";
import { type Changes, canBeAnother, wasDeleted } from "./movedRecords";
import { readRecord } from "./readRecords";
import type { RestoredDraft, ReturnFrame } from "./returnStack";
import { useListedName } from "./useListedName";
import type { EditGuard } from "./useUnsavedEdits";

type Loaded = {
  readonly status: "ready";
  readonly entityKey: string;
  readonly rev: number;
} & RecordView;
type LoadState =
  | { readonly status: "loading"; readonly entityKey: string }
  | { readonly status: "error"; readonly entityKey: string; readonly message: string }
  | Loaded;

/** Whether the record list still has it. True when that can't be told, as when too many match. */
const isListed = (
  target: Parameters<typeof searchRecords>[0],
  schemaId: string,
  id: string,
): Promise<boolean> =>
  searchRecords(target, schemaId, id, 100).then(
    ({ items, truncated }) => truncated || items.some((item) => item.id === id),
    () => true,
  );

const NO_CHANGES: Changes = new Map();

/** Loads the selected record at the latest version and keeps its editor mounted across reloads. */
export function SelectedRecord({
  ready,
  schema,
  entityId,
  client,
  onReload,
  onBeforeCommit,
  onLeaveCurrent,
  onJumpedChange,
  resetToken,
  onNotify,
  onSuggested,
  onSending,
  changes = NO_CHANGES,
  onGone,
  onUnsavedChange,
  adjustments,
  agentFocus,
  followAgent,
  canFollow,
  onShowOnMap,
  title,
}: {
  readonly ready: Extract<ConnectionState, { status: "ready" }>;
  readonly schema: EntitySchema;
  readonly entityId: string;
  readonly client: StudioClient;
  readonly onReload: () => Promise<void>;
  readonly onBeforeCommit: EditGuard["onBeforeCommit"];
  /** Guards returning from a jumped child record when that child has unsaved edits. */
  readonly onLeaveCurrent?: (run: () => void) => void;
  readonly onJumpedChange?: (target: RecordRef | null) => void;
  /** Incremented by the host when re-selecting the root record to clear any jump stack. */
  readonly resetToken?: number;
  readonly onNotify: (notice: InspectorNotice) => void;
  readonly onSuggested?: SchemaInspectorProps["onSuggested"];
  readonly onSending?: SchemaInspectorProps["onSending"];
  /** What the suggestions made in Records do. */
  readonly changes?: Changes;
  /** The record is no longer in the game. */
  readonly onGone?: () => void;
  readonly onUnsavedChange: EditGuard["onUnsavedChange"];
  readonly adjustments?: AdjustmentStore;
  readonly agentFocus: AgentFocus | null;
  readonly followAgent: boolean;
  readonly canFollow?: () => boolean;
  readonly onShowOnMap?: SchemaInspectorProps["onShowOnMap"];
  /** Shown until the list says what it calls this record. Null when an agent picked it. */
  readonly title: string | null;
}) {
  const { id: projectId, head_rev: rev } = ready.project.project;
  const rootKey = `${projectId}:${schema.id}:${entityId}:${resetToken ?? 0}`;
  const [prevRootKey, setPrevRootKey] = useState(rootKey);
  const [jumpStack, setJumpStack] = useState<readonly ReturnFrame[]>([]);
  const [jumpedTarget, setJumpedTarget] = useState<{
    readonly schemaId: string;
    readonly entityId: string;
    readonly title: string | null;
  } | null>(null);
  const [restoredDraft, setRestoredDraft] = useState<RestoredDraft | null>(null);
  const [pendingLeave, setPendingLeave] = useState<{
    readonly message: string;
    readonly run: () => void;
  } | null>(null);
  const tokenRef = useRef(0);
  const childDirtyRef = useRef(new Set<string>());

  if (prevRootKey !== rootKey) {
    setPrevRootKey(rootKey);
    setJumpStack([]);
    setJumpedTarget(null);
    setRestoredDraft(null);
    setPendingLeave(null);
    childDirtyRef.current.clear();
  }

  const activeSchema =
    (jumpedTarget && ready.schemas.find((s) => s.id === jumpedTarget.schemaId)) || schema;
  const activeEntityId = jumpedTarget ? jumpedTarget.entityId : entityId;
  const activeTitle = jumpedTarget ? jumpedTarget.title : title;
  const entityKey = `${projectId}:${activeSchema.id}:${activeEntityId}`;

  /** The version it was opened in. A delete from before that was of another record. */
  const [opened, setOpened] = useState({ entityKey, rev });
  if (opened.entityKey !== entityKey) setOpened({ entityKey, rev });

  const jumpedSchemaId = jumpedTarget?.schemaId ?? null;
  const jumpedEntityId = jumpedTarget?.entityId ?? null;
  useEffect(() => {
    onJumpedChange?.(
      jumpedSchemaId !== null && jumpedEntityId !== null
        ? { schema_id: jumpedSchemaId, id: jumpedEntityId }
        : null,
    );
    return () => onJumpedChange?.(null);
  }, [onJumpedChange, jumpedSchemaId, jumpedEntityId]);

  const hasStashedDirty = jumpStack.some((frame) => frame.draft.dirtyFields.size > 0);
  useEffect(() => {
    onUnsavedChange("stashed", hasStashedDirty);
    return () => onUnsavedChange("stashed", false);
  }, [onUnsavedChange, hasStashedDirty]);

  const handleChildUnsaved = useCallback(
    (part: string, unsaved: boolean, name?: string) => {
      if (part !== "stashed") {
        if (unsaved) childDirtyRef.current.add(part);
        else childDirtyRef.current.delete(part);
      }
      onUnsavedChange(part, unsaved, name);
    },
    [onUnsavedChange],
  );

  /** The last record that was read here, so that one that never was isn't called gone. */
  const wasRead = useRef<string | null>(null);
  const [isGone, setIsGone] = useState<string | null>(null);
  const [load, setLoad] = useState<LoadState>({ status: "loading", entityKey });
  useEffect(() => {
    let active = true;
    setLoad({ status: "loading", entityKey });
    void readRecord(client, projectId, activeSchema.id, activeEntityId, rev).then(
      (view) => {
        if (!active) return;
        wasRead.current = entityKey;
        setLoad({ status: "ready", entityKey, rev, ...view });
      },
      async (e) => {
        const isMissing =
          wasRead.current === entityKey &&
          !(await isListed({ client, projectId, rev }, activeSchema.id, activeEntityId));
        if (!active) return;
        if (isMissing) setIsGone(entityKey);
        else setLoad({ status: "error", entityKey, message: parseErrorPayload(e).message });
      },
    );
    return () => {
      active = false;
    };
  }, [activeEntityId, activeSchema.id, client, entityKey, projectId, rev]);
  const listedName = useListedName(client, projectId, activeSchema.id, activeEntityId, rev);
  const lists = activeSchema.fields.flatMap((field) => field.display?.names ?? []);
  const names = useNames(client, projectId, rev, lists);
  // A record and its names change together, so the last pair stays until the next is complete.
  const [shown, setShown] = useState<{ readonly record: Loaded; readonly names: Names } | null>(
    null,
  );
  if (load.status === "ready" && load.entityKey === entityKey && load.rev === rev && names) {
    if (shown?.record !== load || shown.names !== names) setShown({ record: load, names });
  }

  // What was set aside goes only onto the record it was made for.
  const isSame = (it: { readonly schema_id: string; readonly rev: number }) =>
    !canBeAnother(it.schema_id, it.rev, rev, ready.proposals, changes);
  const [dropped, setDropped] = useState<readonly string[]>([]);
  const frames = jumpStack.filter(isSame);
  const isRestoreStale = restoredDraft !== null && !isSame(restoredDraft);
  if (frames.length < jumpStack.length || isRestoreStale) {
    const lost = jumpStack.filter((frame) => !isSame(frame) && frame.draft.dirtyFields.size > 0);
    const titles = lost.map((frame) => frame.title);
    // Once the record is on screen, its draft is on it and no longer waits here.
    const isWaiting = shown?.record.entityKey !== entityKey;
    if (isRestoreStale && isWaiting && restoredDraft.draft.dirtyFields.size > 0)
      titles.push(activeTitle ?? activeSchema.label);
    setJumpStack(frames);
    if (isRestoreStale) setRestoredDraft(null);
    if (titles.length > 0) setDropped((prev) => [...prev, ...titles]);
  }
  useEffect(() => {
    if (dropped.length === 0) return;
    setDropped([]);
    for (const name of dropped)
      onNotify({
        title: `Unsaved changes to ${name} were dropped`,
        description: "Records can have moved in the new version, so they may not belong there.",
        type: "info",
      });
  }, [dropped, onNotify]);

  const topFrame = jumpStack.at(-1);
  const popBack = () => {
    setPendingLeave(null);
    const top = jumpStack.at(-1);
    if (!top) return;
    const remaining = jumpStack.slice(0, -1);
    tokenRef.current += 1;
    childDirtyRef.current.clear();
    setJumpStack(remaining);
    setJumpedTarget(
      remaining.length === 0 && top.schema_id === schema.id && top.entity_id === entityId
        ? null
        : { schemaId: top.schema_id, entityId: top.entity_id, title: top.title },
    );
    setRestoredDraft({
      token: tokenRef.current,
      schema_id: top.schema_id,
      entity_id: top.entity_id,
      rev: top.rev,
      draft: top.draft,
    });
  };
  // By the time a question is answered, a new version can have changed where Back goes.
  const latestPop = useRef(popBack);
  latestPop.current = popBack;
  const isDeleted = wasDeleted(
    { schema_id: activeSchema.id, id: activeEntityId },
    opened.rev,
    ready.proposals,
    changes,
  );
  const hasToLeave = isDeleted || isGone === entityKey;
  const leaveGone = useRef(() => {});
  leaveGone.current = () => {
    setIsGone(null);
    wasRead.current = null;
    if (topFrame) popBack();
    else onGone?.();
  };
  useEffect(() => {
    if (hasToLeave) leaveGone.current();
  }, [hasToLeave]);
  const handleBack = () => {
    if (!topFrame) return;
    if (onLeaveCurrent) {
      onLeaveCurrent(() => latestPop.current());
    } else if (childDirtyRef.current.size > 0) {
      setPendingLeave({
        message: "Going back will drop unsaved changes to this record.",
        run: () => latestPop.current(),
      });
    } else {
      popBack();
    }
  };
  const handleJumpRecord = (
    target: RecordRef,
    frame: ReturnFrame,
    targetLabel?: string,
    hasUnstashedText = false,
  ) => {
    if (target.schema_id === activeSchema.id && target.id === activeEntityId) return;
    if (!ready.schemas.some((s) => s.id === target.schema_id)) return;
    const doJump = () => {
      setPendingLeave(null);
      childDirtyRef.current.clear();
      setJumpStack((prev) => [...prev, frame]);
      setJumpedTarget({
        schemaId: target.schema_id,
        entityId: target.id,
        title: targetLabel ?? null,
      });
      setRestoredDraft(null);
    };
    const hasSuggestionText = [...childDirtyRef.current].some(
      (part) => part !== "draft" && part !== "stashed",
    );
    if (hasUnstashedText || hasSuggestionText) {
      if (onLeaveCurrent) {
        onLeaveCurrent(doJump);
      } else {
        setPendingLeave({
          message: "Opening this record will drop half-typed text that can't be saved yet.",
          run: doJump,
        });
      }
      return;
    }
    doJump();
  };

  const backBar = topFrame ? (
    <div className="crt-inspector-return">
      <ActionTooltip
        label={
          topFrame.draft.dirtyFields.size > 0
            ? `Return to ${topFrame.title} and restore unsaved edits`
            : `Return to ${topFrame.title}`
        }
      >
        <Button type="button" variant="secondary" size="sm" onClick={handleBack}>
          <span aria-hidden="true">← </span>
          <span className="crt-one-line">Back to {topFrame.title}</span>
        </Button>
      </ActionTooltip>
    </div>
  ) : null;

  if (load.status === "error" && load.entityKey === entityKey)
    return (
      <div className="crt-inspector">
        {backBar}
        <SlimAlert tone="danger" title="This record can't be read.">
          {load.message}
        </SlimAlert>
      </div>
    );
  if (shown?.record.entityKey !== entityKey)
    return (
      <div className="crt-inspector">
        {backBar}
        <p className="wb-empty">Loading…</p>
      </div>
    );

  return (
    <>
      {pendingLeave && (
        <SlimAlert
          tone="warning"
          title="Discard unsaved changes?"
          actions={
            <>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => setPendingLeave(null)}
              >
                Keep editing
              </Button>
              <Button type="button" variant="secondary" size="sm" onClick={pendingLeave.run}>
                Discard
              </Button>
            </>
          }
        >
          {pendingLeave.message}
        </SlimAlert>
      )}
      <SchemaInspector
        projectId={projectId}
        rev={shown.record.rev}
        refreshing={shown.record.rev !== rev}
        schema={activeSchema}
        schemas={ready.schemas}
        record={shown.record.record}
        limits={shown.record.limits}
        availability={shown.record.availability}
        derived={shown.record.derived}
        outcome={shown.record.outcome}
        shared={shown.record.shared}
        memberCapabilities={shown.record.member_capabilities}
        names={shown.names}
        ownNames={shown.record.names}
        title={listedName ?? activeTitle ?? recordLabel(activeSchema, shown.record.record)}
        capabilities={ready.project.capabilities}
        client={client}
        proposals={ready.proposals}
        adjustments={adjustments}
        agentFocus={agentFocus}
        followAgent={followAgent}
        canFollow={canFollow}
        onShowOnMap={onShowOnMap}
        backTarget={
          topFrame
            ? { label: topFrame.title, hasUnsaved: topFrame.draft.dirtyFields.size > 0 }
            : null
        }
        onBack={topFrame ? handleBack : undefined}
        restoredDraft={restoredDraft}
        onJumpRecord={handleJumpRecord}
        onCommitted={onReload}
        onBeforeCommit={onBeforeCommit}
        onReload={onReload}
        onNotify={onNotify}
        onSuggested={onSuggested}
        onSending={onSending}
        onUnsavedChange={handleChildUnsaved}
      />
    </>
  );
}
