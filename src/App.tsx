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
import {
  PREVIEW_PROJECT_ID,
  type StudioClient,
  createPreviewStudioClient,
  createTauriStudioClient,
} from "./ipc/client";
import { ActivityStrip } from "./shell/ActivityStrip";
import { CommandPalette } from "./shell/CommandPalette";
import { WorkbenchShell } from "./shell/WorkbenchShell";
import "./shell/workbench.css";
import { createStudioStore } from "./state/studioStore";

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
    <div>
      <p className="wb-empty" style={{ margin: "0 0 6px" }}>
        {status}
      </p>
      <canvas
        ref={canvasRef}
        width={GBA_WIDTH}
        height={GBA_HEIGHT}
        style={{
          width: "100%",
          height: "auto",
          display: "block",
          imageRendering: "pixelated",
          border: "1px solid var(--border-hairline)",
        }}
      />
      <div style={{ marginTop: 8 }}>
        <button type="button" className="wb-btn" onClick={toggleHoldA}>
          {holdingA ? "Release A" : "Hold A"}
        </button>
      </div>
    </div>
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
            <ul style={{ listStyle: "none", margin: 0, padding: 0 }}>
              {ready.schemas.map((schema) => (
                <li key={schema.id} style={{ padding: "4px 2px" }}>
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
          state.selection ? (
            <div>
              <h2 style={{ margin: "0 0 6px", fontSize: 15 }}>{state.selection.label}</h2>
              <p className="wb-palette-meta">
                Schema: {state.selection.schemaId} · Entity ID: {state.selection.entityId}
              </p>
            </div>
          ) : (
            <p className="wb-empty">
              Press <kbd className="wb-kbd">⌘K</kbd> to jump to an entity.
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
