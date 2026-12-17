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
import { Button, EmptyState, KbdHint, SectionCard } from "./ui/primitives";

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
      <p className="wb-emulator-status">{status}</p>
      <canvas
        ref={canvasRef}
        width={GBA_WIDTH}
        height={GBA_HEIGHT}
        className="wb-emulator-canvas"
      />
      <div className="wb-emulator-controls">
        <Button size="sm" aria-pressed={holdingA} onClick={toggleHoldA}>
          {holdingA ? "Release A" : "Hold A"}
        </Button>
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
            <ul className="wb-schema-list">
              {ready.schemas.map((schema) => (
                <li key={schema.id} className="wb-schema-item">
                  <strong>{schema.label}</strong>{" "}
                  <span className="wb-palette-meta">({schema.fields.length} fields)</span>
                </li>
              ))}
            </ul>
          ) : (
            <EmptyState
              message={
                state.connection.status === "error"
                  ? `Load error: ${state.connection.error.message}`
                  : state.connection.status === "idle"
                    ? "No project open."
                    : "No entity schemas loaded."
              }
            />
          )
        }
        workspace={
          state.selection ? (
            <SectionCard title={state.selection.label} variant="recessed">
              <p className="wb-palette-meta">
                Schema: {state.selection.schemaId} · Entity ID: {state.selection.entityId}
              </p>
            </SectionCard>
          ) : (
            <EmptyState
              message={
                <>
                  Press <KbdHint>⌘K</KbdHint> to jump to an entity.
                </>
              }
            />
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
