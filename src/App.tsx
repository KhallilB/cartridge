import { Button } from "@kb.ui/react";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import {
  GBA_HEIGHT,
  GBA_KEY_A,
  GBA_WIDTH,
  bootHomebrew,
  isTauriRuntime,
  paintRgbaFrame,
  stepFrameBinary,
} from "./emulator";
import { SchemaInspector } from "./inspector/SchemaInspector";
import { type EntityRecord, parseEntityGetResponse } from "./inspector/model";
import {
  PREVIEW_PROJECT_ID,
  type StudioClient,
  createPreviewStudioClient,
  createTauriStudioClient,
} from "./ipc/client";
import { parseErrorPayload } from "./ipc/contracts";
import type { EntitySchema } from "./ipc/types";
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
  | { readonly status: "loading"; readonly key: string }
  | { readonly status: "error"; readonly key: string; readonly message: string }
  | { readonly status: "ready"; readonly key: string; readonly record: EntityRecord };

function EntityInspectorSlot({
  ready,
  schema,
  entityId,
  client,
  onReload,
}: {
  readonly ready: Extract<ConnectionState, { status: "ready" }>;
  readonly schema: EntitySchema;
  readonly entityId: string;
  readonly client: StudioClient;
  readonly onReload: () => void;
}) {
  const { id: projectId, head_rev: rev } = ready.project.project;
  const key = `${projectId}:${schema.id}:${entityId}:${rev}`;
  const [load, setLoad] = useState<LoadState>({ status: "loading", key });
  useEffect(() => {
    let active = true;
    setLoad({ status: "loading", key });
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
            ? { status: "ready", key, record: parsed.value.record }
            : { status: "error", key, message: parsed.error },
        );
      })
      .catch(
        (e) => active && setLoad({ status: "error", key, message: parseErrorPayload(e).message }),
      );
    return () => {
      active = false;
    };
  }, [client, entityId, key, projectId, rev, schema.id]);
  if (load.key !== key || load.status === "loading")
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
      onReload={onReload}
    />
  );
}

export interface AppProps {
  readonly client?: StudioClient;
  readonly initialProjectId?: string;
}

export function App({ client: injectedClient, initialProjectId }: AppProps) {
  const client = useMemo<StudioClient>(
    () =>
      injectedClient ??
      (isTauriRuntime() ? createTauriStudioClient() : createPreviewStudioClient()),
    [injectedClient],
  );
  const targetProjectId =
    initialProjectId ?? (client.mode === "preview" ? PREVIEW_PROJECT_ID : null);
  const store = useMemo(() => createStudioStore(client), [client]);
  const state = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
  const [paletteOpen, setPaletteOpen] = useState(false);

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
        setPaletteOpen((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const ready = state.connection.status === "ready" ? state.connection : null;
  const selectedSchema =
    ready && state.selection
      ? (ready.schemas.find((s) => s.id === state.selection?.schemaId) ?? null)
      : null;

  return (
    <>
      <WorkbenchShell
        state={state}
        onOpenPalette={() => setPaletteOpen(true)}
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
          ready && state.selection && selectedSchema ? (
            <EntityInspectorSlot
              ready={ready}
              schema={selectedSchema}
              entityId={state.selection.entityId}
              client={client}
              onReload={() => void store.reconnect()}
            />
          ) : state.selection ? (
            <div>
              <h2 className="wb-selection-heading crt-voice-names">{state.selection.label}</h2>
              <p className="wb-palette-meta">
                Schema: {state.selection.schemaId} · Entity ID: {state.selection.entityId}
              </p>
            </div>
          ) : (
            <p className="wb-empty">
              Press <kbd className="wb-kbd crt-voice-counts">⌘K</kbd> to jump to an entity.
            </p>
          )
        }
        emulator={<EmulatorPreviewSlot />}
        activity={<ActivityStrip state={state} />}
      />
      <CommandPalette
        open={paletteOpen}
        client={client}
        state={state}
        onSelect={(sel) => store.selectEntity(sel)}
        onClose={() => setPaletteOpen(false)}
      />
    </>
  );
}
