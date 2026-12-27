import { useEffect, useRef, useState } from "react";
import type { AdjustmentStore } from "../approvals/adjustments";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema, RecordRef } from "../ipc/types";
import type { RecordView } from "../outcome/model";
import { type Names, useNames } from "../outcome/useNames";
import type { ConnectionState } from "../state/studioStore";
import { SlimAlert } from "../ui/SlimAlert";
import {
  type InspectorNotice,
  SchemaInspector,
  type SchemaInspectorProps,
} from "./SchemaInspector";
import { recordLabel } from "./model";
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

/** Loads the selected record at the latest version and keeps its editor mounted across reloads. */
export function SelectedRecord({
  ready,
  schema,
  entityId,
  client,
  onReload,
  onBeforeCommit,
  onNotify,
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
  readonly onNotify: (notice: InspectorNotice) => void;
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
  const rootKey = `${projectId}:${schema.id}:${entityId}`;
  const [prevRootKey, setPrevRootKey] = useState(rootKey);
  const [jumpStack, setJumpStack] = useState<readonly ReturnFrame[]>([]);
  const [jumpedTarget, setJumpedTarget] = useState<{
    readonly schemaId: string;
    readonly entityId: string;
    readonly title: string | null;
  } | null>(null);
  const [restoredDraft, setRestoredDraft] = useState<RestoredDraft | null>(null);
  const tokenRef = useRef(0);

  if (prevRootKey !== rootKey) {
    setPrevRootKey(rootKey);
    setJumpStack([]);
    setJumpedTarget(null);
    setRestoredDraft(null);
  }

  const activeSchema =
    (jumpedTarget && ready.schemas.find((s) => s.id === jumpedTarget.schemaId)) || schema;
  const activeEntityId = jumpedTarget ? jumpedTarget.entityId : entityId;
  const activeTitle = jumpedTarget ? jumpedTarget.title : title;
  const entityKey = `${projectId}:${activeSchema.id}:${activeEntityId}`;

  const hasStashedDirty = jumpStack.some((frame) => frame.draft.dirtyFields.size > 0);
  useEffect(() => {
    onUnsavedChange("stashed", hasStashedDirty);
    return () => onUnsavedChange("stashed", false);
  }, [onUnsavedChange, hasStashedDirty]);

  const [load, setLoad] = useState<LoadState>({ status: "loading", entityKey });
  useEffect(() => {
    let active = true;
    setLoad({ status: "loading", entityKey });
    void readRecord(client, projectId, activeSchema.id, activeEntityId, rev).then(
      (view) => active && setLoad({ status: "ready", entityKey, rev, ...view }),
      (e) =>
        active && setLoad({ status: "error", entityKey, message: parseErrorPayload(e).message }),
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
  if (load.status === "error" && load.entityKey === entityKey)
    return (
      <SlimAlert tone="danger" title="This record can't be read.">
        {load.message}
      </SlimAlert>
    );
  if (shown?.record.entityKey !== entityKey) return <p className="wb-empty">Loading…</p>;

  const topFrame = jumpStack.at(-1);
  const handleJumpRecord = (target: RecordRef, frame: ReturnFrame, targetLabel?: string) => {
    if (!ready.schemas.some((s) => s.id === target.schema_id)) return;
    setJumpStack((prev) => [...prev, frame]);
    setJumpedTarget({
      schemaId: target.schema_id,
      entityId: target.id,
      title: targetLabel ?? null,
    });
    setRestoredDraft(null);
  };
  const handleBack = () => {
    const top = jumpStack.at(-1);
    if (!top) return;
    const remaining = jumpStack.slice(0, -1);
    tokenRef.current += 1;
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

  return (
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
      backTarget={topFrame ? { label: topFrame.title } : null}
      onBack={topFrame ? handleBack : undefined}
      restoredDraft={restoredDraft}
      onJumpRecord={handleJumpRecord}
      onCommitted={onReload}
      onBeforeCommit={onBeforeCommit}
      onReload={onReload}
      onNotify={onNotify}
      onUnsavedChange={onUnsavedChange}
    />
  );
}
