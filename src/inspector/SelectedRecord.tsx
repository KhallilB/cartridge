import { useEffect, useState } from "react";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema } from "../ipc/types";
import { useNames } from "../outcome/useNames";
import type { ConnectionState } from "../state/studioStore";
import { SlimAlert } from "../ui/SlimAlert";
import type { SchemeId } from "../ui/schemes";
import { type InspectorNotice, SchemaInspector } from "./SchemaInspector";
import { type RecordDetail, parseEntityGetResponse } from "./model";

type LoadState =
  | { readonly status: "loading"; readonly entityKey: string }
  | { readonly status: "error"; readonly entityKey: string; readonly message: string }
  | ({ readonly status: "ready"; readonly entityKey: string; readonly rev: number } & RecordDetail);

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
    // Keep the loaded inspector mounted while refreshing a new revision of the same entity.
    setLoad((prev) =>
      prev.status === "ready" && prev.entityKey === entityKey
        ? prev
        : { status: "loading", entityKey },
    );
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
  const names = useNames(client, projectId, load.status === "ready" ? load.rev : rev, lists);
  if (load.entityKey !== entityKey || load.status === "loading")
    return <p className="wb-empty">Loading…</p>;
  if (load.status === "error")
    return (
      <SlimAlert tone="danger" title="This record can't be read.">
        {load.message}
      </SlimAlert>
    );
  return (
    <SchemaInspector
      projectId={projectId}
      rev={load.rev}
      refreshing={load.rev !== rev}
      schema={schema}
      record={load.record}
      limits={load.limits}
      names={names}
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
