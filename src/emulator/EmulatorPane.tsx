import { Button, Callout, Select, ToggleButton, ToggleGroup, Toolbar, Tooltip } from "@kb.ui/react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ControlsModal,
  GamepadInputSource,
  InputManager,
  KeyboardInputSource,
  type ProfileStore,
  type WorkbenchAction,
  loadProfileStore,
  saveProfileStore,
} from "../input";
import type { StudioClient } from "../ipc/client";
import type { ErrorPayload, ProjectSnapshot } from "../ipc/types";
import { CartridgeDock, type RevisionEntry } from "../ui/cartridge";
import { DEFAULT_SCHEME_ID } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import { AgentInputOverlay } from "./AgentInputOverlay";
import { EmulatorStage } from "./EmulatorStage";
import { type FetchFrame, fetchTauriFrame, isBlankFrame } from "./frames";
import {
  GBA_HEIGHT,
  GBA_WIDTH,
  type InputOwner,
  describeStateError,
  isRunningHead,
  parseEmuInputEvent,
  parseEmuTakeoverEvent,
  parseFrameCapture,
} from "./model";
import { type CommandResult, useEmulatorSession } from "./useEmulatorSession";
import "./emulator.css";

const DOCK_WIDTH_PX = 72;
const SPEEDS = ["1", "2", "4"] as const;
// Numbered from 0 so the pane and MCP clients name the same slot.
const SLOTS = Array.from({ length: 10 }, (_, i) => ({ value: `${i}`, label: `Slot ${i}` }));

export interface EmulatorNotice {
  readonly title: string;
  readonly description: string;
  readonly type: "success";
}

export interface EmulatorPaneProps {
  readonly client: StudioClient;
  readonly project: ProjectSnapshot | null;
  readonly onNotify?: (notice: EmulatorNotice) => void;
  readonly onLoadedRevChange?: (rev: number | null) => void;
  readonly fetchFrame?: FetchFrame;
  /** Supplied by App so studioStore remains the sole studio-event subscriber. */
  readonly agentKeys?: number;
  readonly leaseOwner?: InputOwner | null;
}

interface Problem {
  readonly title: string;
  readonly message: string;
  readonly tone: "warning" | "danger";
}

const problem = (title: string, { code, message }: ErrorPayload): Problem => ({
  title,
  message,
  tone: code === "STATE_INCOMPATIBLE" || code === "NOT_FOUND" ? "warning" : "danger",
});

const KEY_PROBLEM = "Button press not sent";

const inDialog = () =>
  document.activeElement?.closest(
    "dialog, [role='dialog'], [role='alertdialog'], [role='menu'], [role='listbox']",
  ) != null;

export function EmulatorPane({
  client,
  project,
  onNotify,
  onLoadedRevChange,
  fetchFrame = fetchTauriFrame,
  agentKeys: controlledAgentKeys,
  leaseOwner: controlledLeaseOwner,
}: EmulatorPaneProps) {
  const projectId = project?.project.id ?? null;
  const headRev = project?.project.head_rev ?? 0;
  const playtest = project?.capabilities.find((c) => c.kind === "playtest");
  const canPlay = playtest?.available === true;

  const { view, pollError, run, read, control } = useEmulatorSession(client, canPlay);
  const [issue, setIssue] = useState<Problem | null>(null);
  const [loading, setLoading] = useState(false);
  const [slot, setSlot] = useState("0");
  const [art, setArt] = useState<{ projectId: string; src: string } | null>(null);
  const [inputOwner, setInputOwner] = useState<InputOwner>("human");
  const [agentKeys, setAgentKeys] = useState(0);
  const inputOwnerRef = useRef<InputOwner>("human");
  const [controlsOpen, setControlsOpen] = useState(false);
  const [store, setStore] = useState<ProfileStore>(() => loadProfileStore());
  const [controllerId, setControllerId] = useState<string | null>(null);
  const gameRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const controlsTriggerRef = useRef<HTMLButtonElement | null>(null);
  const focusGameRef = useRef(false);
  const shownProjectRef = useRef(projectId);
  const replacedLastGameRef = useRef(false);
  const input = useMemo(
    () =>
      new InputManager({
        keyboard: new KeyboardInputSource(),
        gamepad: new GamepadInputSource(),
        store: loadProfileStore(),
      }),
    [],
  );
  useEffect(() => {
    input.gamepad.attach();
    const syncPad = () => setControllerId(input.gamepad.currentControllerId());
    syncPad();
    window.addEventListener("gamepadconnected", syncPad);
    window.addEventListener("gamepaddisconnected", syncPad);
    return () => {
      window.removeEventListener("gamepadconnected", syncPad);
      window.removeEventListener("gamepaddisconnected", syncPad);
      input.dispose();
    };
  }, [input]);
  const updateStore = useCallback(
    (next: ProfileStore) => {
      input.store = next;
      setStore(next);
      saveProfileStore(next);
    },
    [input],
  );

  const status = view?.status.projectId === projectId ? (view?.status ?? null) : null;
  const loadedRev = status?.rev ?? null;
  useEffect(() => {
    onLoadedRevChange?.(loadedRev);
  }, [loadedRev, onLoadedRevChange]);
  const reportedOwner = status?.inputOwner;
  useEffect(() => {
    if (reportedOwner === undefined) return;
    inputOwnerRef.current = reportedOwner;
    setInputOwner(reportedOwner);
    if (reportedOwner === "human") setAgentKeys(0);
  }, [reportedOwner]);

  useEffect(() => {
    if (controlledLeaseOwner == null) return;
    inputOwnerRef.current = controlledLeaseOwner;
    setInputOwner(controlledLeaseOwner);
    if (controlledLeaseOwner === "human") setAgentKeys(0);
  }, [controlledLeaseOwner]);

  useEffect(() => {
    if (controlledAgentKeys !== undefined) setAgentKeys(controlledAgentKeys);
  }, [controlledAgentKeys]);

  const externalEvents = controlledAgentKeys !== undefined || controlledLeaseOwner !== undefined;
  useEffect(() => {
    if (externalEvents) return;
    return client.subscribeStudioEvents((event) => {
      if (event.kind === "emu.input") {
        const parsed = parseEmuInputEvent(event.payload);
        if (parsed.ok && parsed.value.source === "agent") setAgentKeys(parsed.value.keys);
      } else if (event.kind === "emu.takeover") {
        const parsed = parseEmuTakeoverEvent(event.payload);
        if (!parsed.ok) return;
        inputOwnerRef.current = parsed.value.owner;
        setInputOwner(parsed.value.owner);
        if (parsed.value.owner === "human") setAgentKeys(0);
      }
    });
  }, [client, externalEvents]);

  const changeInputOwner = useCallback(
    async (owner: InputOwner) => {
      const previous = inputOwnerRef.current;
      inputOwnerRef.current = owner;
      setInputOwner(owner);
      if (owner === "human") setAgentKeys(0);
      const res = await run("emu_set_input_owner", { owner });
      if (!res.ok) {
        inputOwnerRef.current = previous;
        setInputOwner(previous);
        setIssue(problem("Controller handoff failed", res.error));
      }
    },
    [run],
  );

  const revokeAgentLease = useCallback(() => {
    if (inputOwnerRef.current !== "agent") return;
    void changeInputOwner("human");
  }, [changeInputOwner]);

  const stopAgent = useCallback(() => {
    void client.mcp?.cancelInFlight?.().catch((err: unknown) => {
      const message = err instanceof Error ? err.message : String(err);
      setIssue(problem("Could not stop agent", { code: "CANCEL_FAILED", message }));
    });
    revokeAgentLease();
  }, [client, revokeAgentLease]);
  const seated =
    status !== null &&
    project !== null &&
    isRunningHead(status, {
      projectId: project.project.id,
      rev: headRev,
      sha256: project.head_blob_sha256,
    });

  const report = useCallback((title: string, result: CommandResult) => {
    setIssue(result.ok ? null : problem(title, result.error));
    return result.ok;
  }, []);

  const onPicture = useCallback(
    (src: string) => projectId !== null && setArt({ projectId, src }),
    [projectId],
  );
  // The first picture can be a fade-in, so saving or reloading replaces it.
  const takePicture = useCallback(() => {
    const canvas = canvasRef.current;
    const screen = canvas?.getContext("2d")?.getImageData(0, 0, GBA_WIDTH, GBA_HEIGHT);
    if (canvas && screen && !isBlankFrame(screen.data.buffer)) onPicture(canvas.toDataURL());
  }, [onPicture]);

  // The last poll can miss a game that just started, so ask, after any load already sent.
  const pauseLeftGame = useCallback(
    async (left: string) => {
      const asked = await read("emu_capture_frame", {});
      const capture = asked.ok ? parseFrameCapture(asked.raw) : null;
      const game = capture?.ok ? capture.value?.status : null;
      if (game?.projectId !== left || game.paused || shownProjectRef.current === left) return;
      // A late answer can describe a game this project's own has already replaced.
      if (replacedLastGameRef.current) return;
      const paused = await control("emu_pause", { paused: true });
      if (!paused.ok) setIssue(problem("The last game is still running", paused.error));
    },
    [control, read],
  );

  const firstPlay = status === null;
  const reload = useCallback(async () => {
    if (!canPlay || projectId === null) return;
    focusGameRef.current = !inDialog();
    takePicture();
    setLoading(true);
    const loaded = await control("emu_reload_latest", { project_id: projectId });
    setLoading(false);
    const left = () => shownProjectRef.current !== projectId;
    if (left()) return;
    if (!report("The game could not be loaded", loaded)) {
      focusGameRef.current = false;
      return;
    }
    replacedLastGameRef.current = true;
    if (!firstPlay) return;
    // A reload keeps the pause, but that pause belonged to the previous project.
    const started = await control("emu_pause", { paused: false });
    if (!left()) report("The game could not be started", started);
  }, [canPlay, control, firstPlay, projectId, report, takePicture]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey) return;
      if (e.key.toLowerCase() === "r") {
        e.preventDefault();
        if (!e.repeat) void reload();
      } else if (e.key === ",") {
        e.preventDefault();
        if (!e.repeat && canPlay && projectId !== null && !inDialog()) setControlsOpen(true);
      }
    };
    const onEscape = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented && !inDialog()) stopAgent();
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    window.addEventListener("keydown", onEscape);
    return () => {
      window.removeEventListener("keydown", onKeyDown, { capture: true });
      window.removeEventListener("keydown", onEscape);
    };
  }, [canPlay, projectId, reload, stopAgent]);

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void listen("emulator:reload", () => {
      if (!disposed) void reload();
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [reload]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new view can mount the game.
  useEffect(() => {
    if (!focusGameRef.current || !gameRef.current) return;
    focusGameRef.current = false;
    // A dialog can open while the game is still loading.
    if (!inDialog()) gameRef.current.focus();
  }, [view]);

  useEffect(() => {
    const left = shownProjectRef.current;
    if (projectId === left) return;
    shownProjectRef.current = projectId;
    replacedLastGameRef.current = false;
    focusGameRef.current = false;
    if (left === null) return;
    setIssue(null);
    // The backend has one session, so a game left behind would keep playing with no controls.
    void pauseLeftGame(left);
  }, [pauseLeftGame, projectId]);

  const onKeys = useCallback(
    async (keys: number) => {
      const sent = await run("emu_input", { keys });
      if (!sent.ok) setIssue(problem(KEY_PROBLEM, sent.error));
      else setIssue((prev) => (prev?.title === KEY_PROBLEM ? null : prev));
      return sent.ok;
    },
    [run],
  );

  const revisions = useMemo<readonly RevisionEntry[]>(
    () =>
      Array.from({ length: headRev }, (_, i) => ({
        id: `r${i + 1}`,
        index: i + 1,
        provenance: "unknown",
      })),
    [headRev],
  );

  const saveState = useCallback(async () => {
    const result = await run("emu_save_state", { slot: Number(slot) });
    if (report("State not saved", result)) {
      takePicture();
      onNotify?.({
        title: `Saved to slot ${slot}`,
        description: `Works with r${status?.rev} until Cartridge closes.`,
        type: "success",
      });
    }
  }, [onNotify, report, run, slot, status?.rev, takePicture]);

  const loadState = useCallback(async () => {
    const result = await control("emu_load_state", { slot: Number(slot) });
    if (result.ok) return setIssue(null);
    const message = describeStateError(result.error, Number(slot));
    setIssue(problem("State not loaded", { ...result.error, message }));
  }, [control, slot]);

  const running = status !== null && !status.paused;
  useEffect(() => {
    input.onHotkeyDown = (action: WorkbenchAction) => {
      if (action === "FastForward") void control("emu_set_speed", { multiplier: 4 });
      else if (action === "Pause") void control("emu_pause", { paused: running });
      else if (action === "ReloadLatest") void reload();
      else if (action === "QuickSave") void saveState();
      else if (action === "QuickLoad") void loadState();
    };
    input.onHotkeyUp = (action: WorkbenchAction) => {
      if (action === "FastForward") void control("emu_set_speed", { multiplier: 1 });
    };
  }, [control, input, loadState, reload, running, saveState]);

  const shown =
    issue ??
    (pollError ? problem("Emulator not answering", { code: "", message: pollError }) : null);
  const alert = shown && (
    <Callout role="alert" tone={shown.tone} title={shown.title}>
      {shown.message}
    </Callout>
  );

  if (project === null || !canPlay) {
    return (
      <div className="emu-pane">
        <p className="wb-empty">
          {project === null
            ? "Open a project to play it here."
            : `Can't play here: ${playtest?.reason ?? "no emulator"}.`}
        </p>
        {alert}
      </div>
    );
  }

  const copyScreenshot = async () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    try {
      // WebKit only allows the copy if the item is created inside the click.
      const png = new Promise<Blob>((resolve, reject) => {
        canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("no image"))));
      });
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
      setIssue(null);
      onNotify?.({
        title: "Screenshot copied",
        description: "240 × 160 PNG, ready to paste.",
        type: "success",
      });
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setIssue(problem("Screenshot not copied", { code: "CLIPBOARD", message }));
    }
  };

  const now =
    status === null
      ? null
      : status.paused
        ? `Paused · ${formatVersionLabel(status.rev)} (frame ${status.frame})`
        : `Playing · ${formatVersionLabel(status.rev)}`;
  const waiting = seated ? null : "New changes ready.";
  const restartLabel = seated ? "Restart game" : "Reload with changes";
  return (
    <div className="emu-pane">
      {status === null ? (
        <div className="emu-stage emu-stage--empty">
          <Button variant="primary" size="sm" loading={loading} onClick={() => void reload()}>
            Play
          </Button>
        </div>
      ) : (
        <EmulatorStage
          key={projectId}
          gameRef={gameRef}
          canvasRef={canvasRef}
          running={running}
          pausedFrame={view}
          fetchFrame={fetchFrame}
          onKeys={onKeys}
          onPicture={onPicture}
          input={input}
          projectId={projectId}
          onHumanInput={revokeAgentLease}
          overlay={
            inputOwner === "agent" || agentKeys !== 0 ? (
              <AgentInputOverlay keys={agentKeys} />
            ) : null
          }
        />
      )}

      <Toolbar appearance="flat" aria-label="Emulator controls" className="emu-controls">
        <div className="emu-transport">
          <Button
            variant="secondary"
            size="sm"
            disabled={status === null}
            onClick={async () =>
              report("Pause failed", await control("emu_pause", { paused: running }))
            }
          >
            {running || status === null ? "Pause" : "Resume"}
          </Button>
          <Tooltip content={`${restartLabel} (⌘R)`}>
            <Button
              variant="ghost"
              size="icon"
              aria-label={restartLabel}
              disabled={status === null}
              loading={loading}
              onClick={() => void reload()}
            >
              <svg
                width="15"
                height="15"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M13.5 8a5.5 5.5 0 1 1-1.35-3.6" />
                <path d="M13.5 2.5v2.75h-2.75" />
              </svg>
            </Button>
          </Tooltip>
          <Tooltip content="Step frame">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Step frame"
              disabled={status === null}
              onClick={async () =>
                report("Step failed", await control("emu_step_frames", { frames: 1 }))
              }
            >
              <svg
                width="15"
                height="15"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M4 3.5v9l6-4.5-6-4.5Z" />
                <path d="M12 3.5v9" />
              </svg>
            </Button>
          </Tooltip>
          <Tooltip content="Copy screenshot">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Copy screenshot"
              disabled={status === null}
              onClick={copyScreenshot}
            >
              <svg
                width="15"
                height="15"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <rect x="2" y="4" width="12" height="9" rx="1.5" />
                <circle cx="8" cy="8.5" r="2.25" />
                <path d="M5.5 4 6.5 2.5h3L10.5 4" />
              </svg>
            </Button>
          </Tooltip>
          <Tooltip content="Controls (⌘,)">
            <Button
              ref={controlsTriggerRef}
              variant="ghost"
              size="sm"
              onClick={() => setControlsOpen(true)}
            >
              Controls
            </Button>
          </Tooltip>
        </div>
        <span
          className="emu-pad-status crt-voice-counts"
          data-connected={controllerId ? "true" : "false"}
        >
          <svg
            width="13"
            height="13"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            aria-hidden="true"
          >
            <rect x="1.5" y="4.5" width="13" height="7" rx="3" />
            <path d="M5 8h2M6 7v2M10.5 7.5h.01M12 8.5h.01" />
          </svg>
          <span>{controllerId ? `Gamepad: ${controllerId}` : "Keyboard only"}</span>
        </span>
        <ToggleGroup
          aria-label="Controller owner"
          className="emu-handoff"
          disabled={status === null}
          value={[inputOwner]}
          onValueChange={(next) => {
            const picked = next.find((v) => v !== inputOwner);
            if (picked === "human" || picked === "agent") void changeInputOwner(picked);
          }}
        >
          <ToggleButton value="human" size="sm">
            Human
          </ToggleButton>
          <ToggleButton value="agent" size="sm">
            Agent
          </ToggleButton>
        </ToggleGroup>
        <Button
          variant="ghost"
          size="sm"
          className="emu-stop-agent"
          disabled={status === null}
          onClick={stopAgent}
        >
          Stop Agent
        </Button>
        <ToggleGroup
          aria-label="Speed"
          className="emu-speed"
          disabled={status === null}
          value={[`${status?.speed ?? 1}`]}
          onValueChange={async (next) => {
            const picked = next.find((v) => v !== `${status?.speed}`);
            if (!picked) return;
            report(
              "Speed not changed",
              await control("emu_set_speed", { multiplier: Number(picked) }),
            );
          }}
        >
          {SPEEDS.map((speed) => (
            <ToggleButton key={speed} value={speed} size="sm">
              {speed}x
            </ToggleButton>
          ))}
        </ToggleGroup>
      </Toolbar>

      {alert}

      <div className="emu-deck">
        <div className="emu-dock">
          <CartridgeDock
            name={project.project.title}
            artSrc={art?.projectId === projectId ? art.src : null}
            scheme={DEFAULT_SCHEME_ID}
            revisions={revisions}
            seated={seated}
            widthPx={DOCK_WIDTH_PX}
            onActivate={() => {
              if (!seated) void reload();
            }}
          />
          <div className="emu-dock-meta">
            <output className="emu-note">{[waiting, now].filter(Boolean).join(" ")}</output>
            <p className="emu-hint">
              <kbd className="wb-kbd crt-voice-counts">⌘R</kbd>{" "}
              {seated ? "restarts" : "loads latest changes"}
            </p>
          </div>
        </div>

        <div className="emu-states">
          <Select
            label="Save slot"
            classNames={{ label: "crt-sr-only" }}
            value={slot}
            options={SLOTS}
            disabled={status === null}
            onValueChange={(next) => next !== null && setSlot(next)}
          />
          <Button variant="secondary" size="sm" disabled={status === null} onClick={saveState}>
            Save state
          </Button>
          <Button variant="secondary" size="sm" disabled={status === null} onClick={loadState}>
            Load state
          </Button>
        </div>
      </div>

      <ControlsModal
        open={controlsOpen}
        onOpenChange={setControlsOpen}
        input={input}
        store={store}
        controllerId={controllerId}
        projectId={projectId}
        onStoreChange={updateStore}
        triggerRef={controlsTriggerRef}
      />
    </div>
  );
}
