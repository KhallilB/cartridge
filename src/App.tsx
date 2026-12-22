import { Button, Toast, Tooltip, createToastManager } from "@kb.ui/react";
import { isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { AgentChatPane } from "./chat/AgentChatPane";
import { AgentsDialog } from "./chat/AgentsDialog";
import { EmulatorPane } from "./emulator/EmulatorPane";
import { HexDiffView, type WorkspaceTab } from "./hex/HexDiffView";
import { DiscardEditsDialog } from "./inspector/DiscardEditsDialog";
import { SelectedRecord } from "./inspector/SelectedRecord";
import {
  PREVIEW_PROJECT_ID,
  type StudioClient,
  createPreviewStudioClient,
  createTauriStudioClient,
} from "./ipc/client";
import { parseErrorPayload } from "./ipc/contracts";
import type { AgentStatus } from "./ipc/types";
import { NewProjectDialog } from "./library/NewProjectFlow";
import { ProjectLibrary } from "./library/ProjectLibrary";
import { ProjectLibraryDialog } from "./library/ProjectLibraryDialog";
import { syncWorkspaceState } from "./library/libraryApi";
import { MapViewer } from "./map/MapViewer";
import { useExportPatch } from "./project/ExportPatchButton";
import type { PickPatchDestination } from "./project/exportPatch";
import type { PickRom } from "./project/openProject";
import { ActivityStrip } from "./shell/ActivityStrip";
import { CommandPalette } from "./shell/CommandPalette";
import { WorkbenchShell } from "./shell/WorkbenchShell";
import "./ui/tokens.css";
import "./shell/workbench.css";
import { type EntitySelection, createStudioStore } from "./state/studioStore";
import { inDialog } from "./ui/inDialog";
import { DEFAULT_SCHEME_ID } from "./ui/schemes";

export const APP_TITLE = "Cartridge";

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
  const [loadedRev, setLoadedRev] = useState<number | null>(null);
  const [agentsOpen, setAgentsOpen] = useState(false);
  const [agentStatus, setAgentStatus] = useState<AgentStatus | null>(null);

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
        const dialogOpen = openDialogShown || newProjectOpen || agentsOpen;
        if (!dialogOpen) setPaletteOpen((prev) => !prev && !inDialog());
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [openDialogShown, newProjectOpen, agentsOpen]);

  /** Runs an action that replaces the open entity, asking first if edits would be lost. */
  const leaveEntity = (run: () => void) => {
    if (unsavedEdits.current) setHeldAction({ run });
    else run();
  };

  const openEntity = (selection: EntitySelection) =>
    leaveEntity(() => {
      store.selectEntity(selection);
      setWorkspaceTab("inspector");
      inspectorTabRef.current?.focus();
    });

  const { agent } = client;
  const isReady = state.connection.status === "ready";
  useEffect(() => {
    if (!agent || !isReady) return;
    let active = true;
    // Unreadable settings leave the status unknown; opening Agent settings is where they get fixed.
    agent.status().then(
      (status) => active && setAgentStatus(status),
      () => {},
    );
    return () => {
      active = false;
    };
  }, [agent, isReady]);

  const openAgents = () => {
    // Setup is where unreadable settings get repaired, so open it either way.
    void agent
      ?.status()
      .then(setAgentStatus, () => {})
      .finally(() => setAgentsOpen(true));
    if (!agent) setAgentsOpen(true);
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

  const canPlay = ready?.project.capabilities.some((c) => c.kind === "playtest" && c.available);
  const loadLatest = async () => {
    try {
      await client.invokeCommand("emu_reload_latest", { project_id: readyProjectId });
    } catch (err) {
      toastManager.add({
        title: "The game could not be loaded",
        description: parseErrorPayload(err).message,
      });
    }
  };

  const inspector =
    ready && state.selection && selectedSchema ? (
      <SelectedRecord
        ready={ready}
        schema={selectedSchema}
        entityId={state.selection.entityId}
        title={state.selection.label}
        scheme={DEFAULT_SCHEME_ID}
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
          onOpenMcp={client.mcp ? openAgents : undefined}
          onOpenAiSetup={client.agent ? openAgents : undefined}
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
              schemas={ready.schemas}
              onOpenEntity={openEntity}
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
                  onSelectLinkedEntity={openEntity}
                />
              )}
              agent={
                <AgentChatPane
                  client={client}
                  projectId={ready.project.project.id}
                  headRev={ready.project.project.head_rev}
                  romSize={ready.project.header.rom_size}
                  loadedRev={loadedRev}
                  schemas={ready.schemas}
                  activity={state.activity}
                  proposals={ready.proposals}
                  onCommitted={() => store.refresh()}
                  agentStatus={agentStatus}
                  onSetUpAgent={openAgents}
                  onLoadLatest={canPlay ? loadLatest : undefined}
                  onBeforeCommit={leaveEntity}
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
        onOpenMcp={client.mcp ? openAgents : undefined}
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
      {(agent || client.mcp) && (
        <AgentsDialog
          open={agentsOpen}
          onClose={() => setAgentsOpen(false)}
          agent={agent}
          mcp={client.mcp}
          status={agentStatus}
          onStatus={setAgentStatus}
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
        onOpenMcp={client.mcp ? openAgents : undefined}
        onOpenAiSetup={client.agent ? openAgents : undefined}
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
