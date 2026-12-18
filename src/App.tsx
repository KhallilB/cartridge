import { Button, Toast, createToastManager } from "@kb.ui/react";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import {
  GBA_HEIGHT,
  GBA_KEY_A,
  GBA_WIDTH,
  bootHomebrew,
  isTauriRuntime,
  paintRgbaFrame,
  stepFrameBinary,
} from "./emulator";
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
import { McpConnectionPanel } from "./mcp/McpConnectionPanel";
import { ExportPatchButton } from "./project/ExportPatchButton";
import { ProjectOpenDialog } from "./project/ProjectOpenDialog";
import { ProjectOpenPanel } from "./project/ProjectOpenPanel";
import type { PickPatchDestination } from "./project/exportPatch";
import type { PickRom } from "./project/openProject";
import { ActivityStrip } from "./shell/ActivityStrip";
import { CommandPalette } from "./shell/CommandPalette";
import { WorkbenchShell } from "./shell/WorkbenchShell";
import "./ui/tokens.css";
import "./shell/workbench.css";
import { type ConnectionState, createStudioStore } from "./state/studioStore";

export const APP_TITLE = "Cartridge";

function EmulatorPreviewSlot() {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const keysRef = useRef<number>(0);
  const [status, setStatus] = useState<string>("Idle");
  const [holdingA, setHoldingA] = useState<boolean>(false);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setStatus("WebView preview (Tauri backend inactive)");
      return;
    }

    let cancelled = false;
    let rafId = 0;

    const tick = async () => {
      if (cancelled) return;
      const ctx = canvasRef.current?.getContext("2d");
      if (ctx) {
        try {
          const frame = await stepFrameBinary(keysRef.current);
          paintRgbaFrame(ctx, frame);
        } catch (err) {
          setStatus(`Frame error: ${String(err)}`);
          return;
        }
      }
      if (!cancelled) {
        rafId = requestAnimationFrame(() => {
          void tick();
        });
      }
    };

    void bootHomebrew()
      .then((rate) => {
        if (cancelled) return;
        setStatus(`Running homebrew (${rate} Hz)`);
        rafId = requestAnimationFrame(() => {
          void tick();
        });
      })
      .catch((err) => {
        if (!cancelled) setStatus(`Boot failed: ${String(err)}`);
      });

    return () => {
      cancelled = true;
      cancelAnimationFrame(rafId);
    };
  }, []);

  const toggleHoldA = () => {
    const next = !holdingA;
    keysRef.current = next ? keysRef.current | GBA_KEY_A : keysRef.current & ~GBA_KEY_A;
    setHoldingA(next);
  };

  return (
    <div className="wb-emu-slot">
      <p className="wb-empty wb-emu-status">{status}</p>
      <canvas ref={canvasRef} width={GBA_WIDTH} height={GBA_HEIGHT} className="wb-emu-canvas" />
      <div className="wb-emu-controls">
        <Button variant="secondary" size="sm" onClick={toggleHoldA}>
          {holdingA ? "Release A" : "Hold A"}
        </Button>
      </div>
    </div>
  );
}

type LoadState =
  | { readonly status: "loading"; readonly entityKey: string }
  | { readonly status: "error"; readonly entityKey: string; readonly message: string }
  | { readonly status: "ready"; readonly entityKey: string; readonly record: EntityRecord };

function EntityInspectorSlot({
  ready,
  schema,
  entityId,
  client,
  onReload,
  onNotify,
  onUnsavedChange,
}: {
  readonly ready: Extract<ConnectionState, { status: "ready" }>;
  readonly schema: EntitySchema;
  readonly entityId: string;
  readonly client: StudioClient;
  readonly onReload: () => Promise<void>;
  readonly onNotify: (notice: InspectorNotice) => void;
  readonly onUnsavedChange: (unsaved: boolean) => void;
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
        setLoad(
          parsed.ok
            ? { status: "ready", entityKey, record: parsed.value.record }
            : { status: "error", entityKey, message: parsed.error },
        );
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
      rev={rev}
      schema={schema}
      record={load.record}
      capabilities={ready.project.capabilities}
      client={client}
      onCommitted={onReload}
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
    () =>
      injectedClient ??
      (isTauriRuntime() ? createTauriStudioClient() : createPreviewStudioClient()),
    [injectedClient],
  );
  const [openedProjectId, setOpenedProjectId] = useState<string | null>(null);
  const [openDialogShown, setOpenDialogShown] = useState(false);
  const canOpen = client.mode === "tauri";
  const targetProjectId =
    openedProjectId ?? initialProjectId ?? (client.mode === "preview" ? PREVIEW_PROJECT_ID : null);
  const store = useMemo(() => createStudioStore(client), [client]);
  const toastManager = useMemo(() => createToastManager(), []);
  const state = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const inspectorTabRef = useRef<HTMLButtonElement>(null);
  const leavingWelcome = useRef(false);
  const unsavedEdits = useRef(false);
  const trackUnsaved = useCallback((unsaved: boolean) => {
    unsavedEdits.current = unsaved;
  }, []);
  const [heldAction, setHeldAction] = useState<{ readonly run: () => void } | null>(null);
  const [workspaceTab, setWorkspaceTab] = useState<WorkspaceTab>("inspector");

  useEffect(() => {
    if (!targetProjectId) {
      return;
    }
    void store.connect(targetProjectId);
    return () => {
      store.disconnect();
    };
  }, [store, targetProjectId]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        if (!openDialogShown) setPaletteOpen((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [openDialogShown]);

  /** Runs an action that replaces the open entity, asking first if edits would be lost. */
  const leaveEntity = (run: () => void) => {
    if (unsavedEdits.current) setHeldAction({ run });
    else run();
  };

  // Reopening the same project leaves the connect effect idle, so resync it explicitly.
  const showProject = (projectId: string) => {
    if (projectId === targetProjectId) void store.reconnect();
    else leaveEntity(() => setOpenedProjectId(projectId));
  };

  const openFromWelcome = (projectId: string) => {
    leavingWelcome.current = true;
    showProject(projectId);
  };

  const ready = state.connection.status === "ready" ? state.connection : null;
  const readyProjectId = ready?.project.project.id;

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
        onReload={() => store.reconnect()}
        onNotify={(notice) => {
          toastManager.add(notice);
        }}
        onUnsavedChange={trackUnsaved}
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
        <ProjectOpenPanel client={client} pickRom={pickRom} onOpened={openFromWelcome} />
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
              tab={workspaceTab}
              onTabChange={setWorkspaceTab}
              inspector={inspector}
              inspectorTabRef={inspectorTabRef}
            />
          ) : (
            inspector
          )
        }
        exportPatch={
          <ExportPatchButton
            client={client}
            project={ready?.project ?? null}
            toasts={toastManager}
            pickDestination={pickPatchDestination}
          />
        }
        connect={client.mcp && <McpConnectionPanel access={client.mcp} />}
        emulator={<EmulatorPreviewSlot />}
        activity={<ActivityStrip state={state} />}
      />
      <ProjectOpenDialog
        open={openDialogShown}
        onClose={() => setOpenDialogShown(false)}
        client={client}
        pickRom={pickRom}
        onOpened={showProject}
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
