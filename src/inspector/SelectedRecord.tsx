import { useEffect, useState } from "react";
import type { AdjustmentStore } from "../approvals/adjustments";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema } from "../ipc/types";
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
  const entityKey = `${projectId}:${schema.id}:${entityId}`;
  const [load, setLoad] = useState<LoadState>({ status: "loading", entityKey });
  useEffect(() => {
    let active = true;
    setLoad({ status: "loading", entityKey });
    void readRecord(client, projectId, schema.id, entityId, rev).then(
      (view) => active && setLoad({ status: "ready", entityKey, rev, ...view }),
      (e) =>
        active && setLoad({ status: "error", entityKey, message: parseErrorPayload(e).message }),
    );
    return () => {
      active = false;
    };
  }, [client, entityId, entityKey, projectId, rev, schema.id]);
  const listedName = useListedName(client, projectId, schema.id, entityId, rev);
  const lists = schema.fields.flatMap((field) => field.display?.names ?? []);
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
  return (
    <SchemaInspector
      projectId={projectId}
      rev={shown.record.rev}
      refreshing={shown.record.rev !== rev}
      schema={schema}
      schemas={ready.schemas}
      record={shown.record.record}
      limits={shown.record.limits}
      availability={shown.record.availability}
      derived={shown.record.derived}
      outcome={shown.record.outcome}
      shared={shown.record.shared}
      names={shown.names}
      ownNames={shown.record.names}
      title={listedName ?? title ?? recordLabel(schema, shown.record.record)}
      capabilities={ready.project.capabilities}
      client={client}
      proposals={ready.proposals}
      adjustments={adjustments}
      agentFocus={agentFocus}
      followAgent={followAgent}
      canFollow={canFollow}
      onShowOnMap={onShowOnMap}
      onCommitted={onReload}
      onBeforeCommit={onBeforeCommit}
      onReload={onReload}
      onNotify={onNotify}
      onUnsavedChange={onUnsavedChange}
    />
  );
}
