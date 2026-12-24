import { useEffect, useState } from "react";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema } from "../ipc/types";
import { type Names, useNames } from "../outcome/useNames";
import type { ConnectionState } from "../state/studioStore";
import { SlimAlert } from "../ui/SlimAlert";
import type { SchemeId } from "../ui/schemes";
import { type InspectorNotice, SchemaInspector } from "./SchemaInspector";
import { type RecordDetail, parseEntityGetResponse } from "./model";

type Loaded = {
  readonly status: "ready";
  readonly entityKey: string;
  readonly rev: number;
} & RecordDetail;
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
  agentFocus,
  followAgent,
  scheme,
  title,
}: {
  readonly ready: Extract<ConnectionState, { status: "ready" }>;
  readonly schema: EntitySchema;
  readonly entityId: string;
  readonly client: StudioClient;
  readonly onReload: () => Promise<void>;
  readonly onBeforeCommit: (run: () => void) => void;
  readonly onNotify: (notice: InspectorNotice) => void;
  readonly onUnsavedChange: (unsaved: boolean) => void;
  readonly agentFocus: AgentFocus | null;
  readonly followAgent: boolean;
  readonly scheme: SchemeId;
  readonly title: string;
}) {
  const { id: projectId, head_rev: rev } = ready.project.project;
  const entityKey = `${projectId}:${schema.id}:${entityId}`;
  const [load, setLoad] = useState<LoadState>({ status: "loading", entityKey });
  useEffect(() => {
    let active = true;
    setLoad({ status: "loading", entityKey });
    void client
      .invokeCommand("entity_get", {
        project_id: projectId,
        schema_id: schema.id,
        entity_id: entityId,
        rev,
      })
      .then((raw) => {
        if (!active) return;
        const parsed = parseEntityGetResponse(raw);
        if (!parsed.ok) {
          setLoad({ status: "error", entityKey, message: parsed.error });
          return;
        }
        const { project_id, rev: loadedRev, ...detail } = parsed.value;
        const { record } = detail;
        if (
          project_id !== projectId ||
          loadedRev !== rev ||
          record.schema_id !== schema.id ||
          record.id !== entityId
        ) {
          setLoad({
            status: "error",
            entityKey,
            message: "The reply was for a different record",
          });
          return;
        }
        setLoad({ status: "ready", entityKey, rev: loadedRev, ...detail });
      })
      .catch(
        (e) =>
          active && setLoad({ status: "error", entityKey, message: parseErrorPayload(e).message }),
      );
    return () => {
      active = false;
    };
  }, [client, entityId, entityKey, projectId, rev, schema.id]);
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
      names={shown.names}
      title={title}
      scheme={scheme}
      capabilities={ready.project.capabilities}
      client={client}
      proposals={ready.proposals}
      agentFocus={agentFocus}
      followAgent={followAgent}
      onCommitted={onReload}
      onBeforeCommit={onBeforeCommit}
      onReload={() => {
        void onReload();
      }}
      onNotify={onNotify}
      onUnsavedChange={onUnsavedChange}
    />
  );
}
