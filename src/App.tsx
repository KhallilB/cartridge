import { Button, Toast, Tooltip, createToastManager } from "@kb.ui/react";
import { isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { AgentFocus } from "./approvals/model";
import { AgentChatPane } from "./chat/AgentChatPane";
import { AgentSetupDialog } from "./chat/AgentSetupDialog";
import { EmulatorPane } from "./emulator/EmulatorPane";
import { HexDiffView, type WorkspaceTab } from "./hex/HexDiffView";
import { DiscardEditsDialog } from "./inspector/DiscardEditsDialog";
import { type InspectorNotice, SchemaInspector } from "./inspector/SchemaInspector";
import { type EntityRecord, parseEntityGetResponse } from "./inspector/model";
import {
  PREVIEW_PROJECT_ID,
  type StudioClient,
  createPreviewStudioClient,
  createTauriStudioClient,
} from "./ipc/client";
import { parseErrorPayload } from "./ipc/contracts";
import type { EntitySchema } from "./ipc/types";
import { NewProjectDialog } from "./library/NewProjectFlow";
import { ProjectLibrary } from "./library/ProjectLibrary";
import { ProjectLibraryDialog } from "./library/ProjectLibraryDialog";
import { syncWorkspaceState } from "./library/libraryApi";
import { MapViewer } from "./map/MapViewer";
import { McpConnectionDialog } from "./mcp/McpConnectionPanel";
import { useExportPatch } from "./project/ExportPatchButton";
import type { PickPatchDestination } from "./project/exportPatch";
import type { PickRom } from "./project/openProject";
import { ActivityStrip } from "./shell/ActivityStrip";
import { CommandPalette } from "./shell/CommandPalette";
import { WorkbenchShell } from "./shell/WorkbenchShell";
import "./ui/tokens.css";
import "./shell/workbench.css";
import { type ConnectionState, createStudioStore } from "./state/studioStore";
import { inDialog } from "./ui/inDialog";

export const APP_TITLE = "Cartridge";

type LoadState =
  | { readonly status: "loading"; readonly entityKey: string }
  | { readonly status: "error"; readonly entityKey: string; readonly message: string }
  | {
      readonly status: "ready";
      readonly entityKey: string;
      readonly rev: number;
      readonly record: EntityRecord;
    };

function EntityInspectorSlot({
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
        const { project_id, rev: loadedRev, record } = parsed.value;
        if (
          project_id !== projectId ||
          loadedRev !== rev ||
          record.schema_id !== schema.id ||
          record.id !== entityId
        ) {
          setLoad({
            status: "error",
            entityKey,
            message: "Entity response does not match request",
          });
          return;
        }
        setLoad({ status: "ready", entityKey, rev: loadedRev, record });
      })
      .catch(
        (e) =>
          active && setLoad({ status: "error", entityKey, message: parseErrorPayload(e).message }),
      );
    return () => {
      active = false;
    };
  }, [client, entityId, entityKey, projectId, rev, schema.id]);
  if (load.entityKey !== entityKey || load.status === "loading")
    return <p className="wb-empty">Loading entity…</p>;
  if (load.status === "error")
    return <p className="wb-empty">Failed to load entity: {load.message}</p>;
  return (
    <SchemaInspector
      projectId={projectId}
      rev={load.rev}
      refreshing={load.rev !== rev}
      schema={schema}
      record={load.record}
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

export interface AppProps {
  readonly client?: StudioClient;
  readonly initialProjectId?: string;
  readonly pickRom?: PickRom;
  readonly pickPatchDestination?: PickPatchDestination;
}

export function App({
  client: injectedClient,
  initialProjectId,
  pickRom,
  pickPatchDestination,
}: AppProps) {
  const client = useMemo<StudioClient>(
    () => injectedClient ?? (isTauri() ? createTauriStudioClient() : createPreviewStudioClient()),
    [injectedClient],
  );
  const [openDialogShown, setOpenDialogShown] = useState(false);
  const [newProjectOpen, setNewProjectOpen] = useState(false);
  const canOpen = client.mode === "tauri";
  const [targetProjectId, setTargetProjectId] = useState<string | null>(
    () => initialProjectId ?? (client.mode === "preview" ? PREVIEW_PROJECT_ID : null),
  );
  const unsavedEdits = useRef(false);
  const store = useMemo(
    () => createStudioStore(client, { canFollow: () => !unsavedEdits.current }),
    [client],
  );
  const toastManager = useMemo(() => createToastManager(), []);
  const state = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const inspectorTabRef = useRef<HTMLButtonElement>(null);
  const leavingWelcome = useRef(false);
  const trackUnsaved = useCallback((unsaved: boolean) => {
    unsavedEdits.current = unsaved;
  }, []);
  const [heldAction, setHeldAction] = useState<{ readonly run: () => void } | null>(null);
  const [workspaceTab, setWorkspaceTab] = useState<WorkspaceTab>("inspector");
  const [explorerOpen, setExplorerOpen] = useState(true);
  const [emulatorOpen, setEmulatorOpen] = useState(true);
  const [loadedRev, setLoadedRev] = useState<number | null>(null);
  const [mcpDialogOpen, setMcpDialogOpen] = useState(false);
  const [agentSetupOpen, setAgentSetupOpen] = useState(false);

  useEffect(() => {
    if (!targetProjectId) {
      return;
    }
    void store.connect(targetProjectId);
    return () => {
      store.disconnect();
    };
  }, [store, targetProjectId]);

  const ready = state.connection.status === "ready" ? state.connection : null;
  const readyProjectId = ready?.project.project.id;
  const { selection } = state;
  /** Tells MCP clients what is open here. */
  const syncWorkspace = useCallback(
    (activeProjectId: string | null) => {
      if (client.mode !== "tauri") return;
      void syncWorkspaceState(client, {
        active_project_id: activeProjectId,
        active_pane: workspaceTab,
        selected_entity:
          activeProjectId && activeProjectId === readyProjectId && selection
            ? { schema_id: selection.schemaId, entity_id: selection.entityId }
            : null,
        emulator_status: null,
        human_takeover: false,
      }).catch(() => {});
    },
    [client, readyProjectId, selection, workspaceTab],
  );
  useEffect(() => {
    if (targetProjectId) syncWorkspace(targetProjectId);
  }, [syncWorkspace, targetProjectId]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        const dialogOpen = openDialogShown || newProjectOpen || mcpDialogOpen || agentSetupOpen;
        if (!dialogOpen) setPaletteOpen((prev) => !prev && !inDialog());
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "b" && !inDialog()) {
        e.preventDefault();
        setExplorerOpen((prev) => !prev);
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "e" && !inDialog()) {
        e.preventDefault();
        setEmulatorOpen((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [openDialogShown, newProjectOpen, mcpDialogOpen, agentSetupOpen]);

  /** Runs an action that replaces the open entity, asking first if edits would be lost. */
  const leaveEntity = (run: () => void) => {
    if (unsavedEdits.current) setHeldAction({ run });
    else run();
  };

  // Reopening the same project leaves the connect effect idle, so resync it explicitly.
  const showProject = (projectId: string) => {
    if (projectId === targetProjectId) void store.reconnect();
    else leaveEntity(() => setTargetProjectId(projectId));
  };

  const closeDeleted = (projectId: string) => {
    if (projectId !== targetProjectId) return;
    setTargetProjectId(null);
    syncWorkspace(null);
    setOpenDialogShown(false);
  };

  const openFromWelcome = (projectId: string) => {
    leavingWelcome.current = true;
    showProject(projectId);
  };

  const exportPatchAction = useExportPatch({
    client,
    project: ready?.project ?? null,
    toasts: toastManager,
    pickDestination: pickPatchDestination,
  });
  const focusSeq = state.agentFocus?.seq ?? 0;

  useEffect(() => {
    if (state.followAgent && focusSeq > 0 && !unsavedEdits.current) setWorkspaceTab("inspector");
  }, [state.followAgent, focusSeq]);

  // The welcome screen unmounts with the pressed button, which would drop keyboard focus.
  useEffect(() => {
    if (!readyProjectId || !leavingWelcome.current) return;
    leavingWelcome.current = false;
    if (document.activeElement === document.body) inspectorTabRef.current?.focus();
  }, [readyProjectId]);
  const selectedSchema =
    ready && state.selection
      ? (ready.schemas.find((s) => s.id === state.selection?.schemaId) ?? null)
      : null;

  const inspector =
    ready && state.selection && selectedSchema ? (
      <EntityInspectorSlot
        ready={ready}
        schema={selectedSchema}
        entityId={state.selection.entityId}
        client={client}
        onReload={() => store.refresh()}
        onBeforeCommit={leaveEntity}
        onNotify={(notice) => {
          toastManager.add(notice);
        }}
        onUnsavedChange={trackUnsaved}
        agentFocus={state.agentFocus}
        followAgent={state.followAgent}
      />
    ) : state.selection ? (
      <div>
        <h2 className="wb-selection-heading crt-voice-names">{state.selection.label}</h2>
        <p className="wb-palette-meta">
          Schema: {state.selection.schemaId} · Entity ID: {state.selection.entityId}
        </p>
      </div>
    ) : canOpen && !ready && state.connection.status !== "loading" ? (
      <section aria-labelledby="welcome-heading">
        <h2 id="welcome-heading" className="wb-selection-heading crt-voice-names">
          Open a game to start
        </h2>
        <ProjectLibrary
          // Reloads after the library dialog, which can rename or delete what this lists.
          key={String(openDialogShown)}
          client={client}
          onOpened={openFromWelcome}
          onDeleted={closeDeleted}
          onNewProject={() => setNewProjectOpen(true)}
          onOpenMcp={client.mcp ? () => setMcpDialogOpen(true) : undefined}
          onOpenAiSetup={client.agent ? () => setAgentSetupOpen(true) : undefined}
        />
      </section>
    ) : (
      <p className="wb-empty">
        Press <kbd className="wb-kbd crt-voice-counts">⌘K</kbd> to jump to an entity.
      </p>
    );

  return (
    <Toast.Provider toastManager={toastManager} timeout={2000} limit={3}>
      <WorkbenchShell
        state={state}
        explorerOpen={explorerOpen}
        onToggleExplorer={() => setExplorerOpen((prev) => !prev)}
        emulatorOpen={emulatorOpen}
        onToggleEmulator={() => setEmulatorOpen((prev) => !prev)}
        onOpenPalette={() => setPaletteOpen(true)}
        onOpenProject={canOpen ? () => setOpenDialogShown(true) : undefined}
        onReconnect={() => {
          void store.reconnect();
        }}
        explorer={
          ready && ready.schemas.length > 0 ? (
            <ul className="wb-schema-list">
              {ready.schemas.map((schema) => (
                <li key={schema.id} className="wb-schema-item">
                  <strong>{schema.label}</strong>{" "}
                  <span className="wb-palette-meta">({schema.fields.length} fields)</span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="wb-empty">
              {state.connection.status === "error"
                ? `Load error: ${state.connection.error.message}`
                : state.connection.status === "idle"
                  ? "No project open."
                  : "No entity schemas loaded."}
            </p>
          )
        }
        workspace={
          ready ? (
            <HexDiffView
              key={ready.project.project.id}
              client={client}
              projectId={ready.project.project.id}
              headRev={ready.project.project.head_rev}
              romSize={ready.project.header.rom_size}
              capabilities={ready.project.capabilities}
              proposals={ready.proposals}
              tab={workspaceTab}
              onTabChange={setWorkspaceTab}
              inspector={inspector}
              map={(view, onViewChange) => (
                <MapViewer
                  client={client}
                  projectId={ready.project.project.id}
                  headRev={ready.project.project.head_rev}
                  schemas={ready.schemas}
                  view={view}
                  onViewChange={onViewChange}
                  onSelectLinkedEntity={(sel) => {
                    leaveEntity(() => {
                      store.selectEntity(sel);
                      setWorkspaceTab("inspector");
                      inspectorTabRef.current?.focus();
                    });
                  }}
                />
              )}
              agent={
                <AgentChatPane
                  client={client}
                  projectId={ready.project.project.id}
                  headRev={ready.project.project.head_rev}
                  loadedRev={loadedRev}
                  schemas={ready.schemas}
                  activity={state.activity}
                  proposals={ready.proposals}
                  onCommitted={() => store.refresh()}
                  onBeforeRewind={leaveEntity}
                  onNotify={(notice) => toastManager.add(notice)}
                />
              }
              inspectorTabRef={inspectorTabRef}
              onCommitted={() => store.refresh()}
              onBeforeCommit={leaveEntity}
              onNotify={(notice) => toastManager.add(notice)}
            />
          ) : (
            inspector
          )
        }
        exportPatchAction={exportPatchAction}
        onOpenMcp={client.mcp ? () => setMcpDialogOpen(true) : undefined}
        followAgentControl={
          <Tooltip
            content={
              state.followAgent
                ? "Following Agent — click to stop jumping to agent focus"
                : "Follow Agent — auto-jump the Inspector to the entity the agent is working on"
            }
          >
            <Button
              variant={state.followAgent ? "primary" : "secondary"}
              size="sm"
              className="wb-follow-btn"
              aria-label="Follow Agent"
              aria-pressed={state.followAgent}
              onClick={() => {
                const enabled = !state.followAgent;
                const f = state.agentFocus;
                const diff =
                  enabled &&
                  f &&
                  (state.selection?.schemaId !== f.schemaId ||
                    state.selection?.entityId !== f.entityId);
                if (diff) leaveEntity(() => store.setFollowAgent(true));
                else store.setFollowAgent(enabled);
              }}
            >
              <svg
                width="14"
                height="14"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                className="wb-follow-icon"
                aria-hidden="true"
              >
                <circle cx="8" cy="8" r="5" />
                <circle cx="8" cy="8" r="1.5" className="wb-follow-dot" fill="currentColor" />
              </svg>
              <span>Follow</span>
            </Button>
          </Tooltip>
        }
        emulator={
          <EmulatorPane
            client={client}
            project={ready?.project ?? null}
            onLoadedRevChange={setLoadedRev}
            onNotify={(notice) => toastManager.add(notice)}
            agentKeys={state.emuAgentKeys}
          />
        }
        activity={<ActivityStrip state={state} />}
      />
      {client.mcp && (
        <McpConnectionDialog
          access={client.mcp}
          open={mcpDialogOpen}
          onClose={() => setMcpDialogOpen(false)}
        />
      )}
      {client.agent && (
        <AgentSetupDialog
          agent={client.agent}
          open={agentSetupOpen}
          onClose={() => setAgentSetupOpen(false)}
        />
      )}
      <ProjectLibraryDialog
        open={openDialogShown}
        onClose={() => setOpenDialogShown(false)}
        client={client}
        activeProjectId={readyProjectId ?? null}
        onOpened={showProject}
        onDeleted={closeDeleted}
        onNewProject={() => setNewProjectOpen(true)}
        onOpenMcp={client.mcp ? () => setMcpDialogOpen(true) : undefined}
        onOpenAiSetup={client.agent ? () => setAgentSetupOpen(true) : undefined}
      />
      <NewProjectDialog
        open={newProjectOpen}
        onClose={() => setNewProjectOpen(false)}
        client={client}
        pickRom={pickRom}
        onCreated={openFromWelcome}
      />
      <DiscardEditsDialog
        open={heldAction !== null}
        onKeep={() => setHeldAction(null)}
        onDiscard={() => {
          setHeldAction(null);
          heldAction?.run();
        }}
        discardFocusRef={inspectorTabRef}
      />
      <CommandPalette
        open={paletteOpen}
        client={client}
        state={state}
        onSelect={(sel) => {
          const show = () => {
            store.selectEntity(sel);
            setWorkspaceTab("inspector");
          };
          const { selection } = state;
          const same = selection?.schemaId === sel.schemaId && selection.entityId === sel.entityId;
          if (same) show();
          else leaveEntity(show);
        }}
        onClose={() => setPaletteOpen(false)}
        fallbackFocusRef={inspectorTabRef}
      />
      <Toast.Viewport
        placement="bottom-end"
        className="wb-toast-viewport"
        aria-label="Notifications"
      />
    </Toast.Provider>
  );
}
