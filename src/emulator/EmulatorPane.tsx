import { Button, Select, ToggleButton, ToggleGroup, Toolbar, Tooltip } from "@kb.ui/react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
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
import type { ErrorPayload, ProjectSnapshot, ProposalSummary } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import { SlimAlert } from "../ui/SlimAlert";
import { CartridgeDock, type RevisionEntry } from "../ui/cartridge";
import { DIALOG, inDialog } from "../ui/inDialog";
import { DEFAULT_SCHEME_ID, EMPTY_SCHEME_ID, type SchemeId } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import { EmulatorStage } from "./EmulatorStage";
import { PlayController } from "./controller/PlayController";
import { NO_WORK, followSuggestions } from "./controller/agentWork";
import { createControllerMotion } from "./controller/motion";
import { type FetchFrame, fetchTauriFrame, isBlankFrame } from "./frames";
import {
  GBA_HEIGHT,
  GBA_WIDTH,
  type InputOwner,
  describeStateError,
  isRunningHead,
  parseFrameCapture,
} from "./model";
import { type CommandResult, useEmulatorSession } from "./useEmulatorSession";
import "./emulator.css";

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
  readonly scheme?: SchemeId;
  /** Filled with the loader Cmd+R uses, so other panes load a build the same way. */
  readonly reloadRef?: RefObject<(() => Promise<void>) | null>;
  readonly onLookInside?: () => void;
  /** Escape has a panel to close first, so it shouldn't stop the agent yet. */
  readonly escapeCloses?: boolean;
  /** Supplied by App so studioStore remains the sole studio-event subscriber. */
  readonly agentKeys?: number;
  /** Records the agent has read in this turn. */
  readonly agentReads?: number;
  readonly proposals?: readonly ProposalSummary[];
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

const NO_PROPOSALS: readonly ProposalSummary[] = [];
/** Past the second it expires in, which is all the runtime stores. */
const EXPIRY_MARGIN_MS = 1000;
const KEY_PROBLEM = "Button press not sent";

export function EmulatorPane({
  client,
  project,
  onNotify,
  onLoadedRevChange,
  fetchFrame = fetchTauriFrame,
  scheme = DEFAULT_SCHEME_ID,
  reloadRef,
  onLookInside,
  escapeCloses = false,
  agentKeys = 0,
  agentReads = 0,
  proposals = NO_PROPOSALS,
}: EmulatorPaneProps) {
  const projectId = project?.project.id ?? null;
  const headRev = project?.project.head_rev ?? 0;
  const playtest = project?.capabilities.find((c) => c.kind === "playtest");
  const canPlay = playtest?.available === true;

  const { view, pollError, run, read, control, handOver } = useEmulatorSession(client, canPlay);
  const [issue, setIssue] = useState<Problem | null>(null);
  const [loading, setLoading] = useState(false);
  const [slot, setSlot] = useState("0");
  const [art, setArt] = useState<{ projectId: string; src: string } | null>(null);
  const [controlsOpen, setControlsOpen] = useState(false);
  const [store, setStore] = useState<ProfileStore>(() => loadProfileStore());
  const [controllerId, setControllerId] = useState<string | null>(null);
  const gameRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const controlsTriggerRef = useRef<HTMLButtonElement | null>(null);
  const controlsReturnRef = useRef<HTMLElement | null>(null);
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
  const [controller] = useState(() => createControllerMotion());
  const pressOnScreen = useCallback(
    (keys: number) => {
      input.screenKeys = keys;
    },
    [input],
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
  const inputOwner = status?.inputOwner ?? "human";
  // A ref keeps the callback below stable; a new one makes the stage release the player's keys.
  const inputOwnerRef = useRef(inputOwner);
  useEffect(() => {
    inputOwnerRef.current = inputOwner;
  }, [inputOwner]);

  const changeInputOwner = useCallback(
    async (owner: InputOwner) => {
      const previous = inputOwnerRef.current;
      // One key press asks twice before React renders; only the first may hand over.
      inputOwnerRef.current = owner;
      const res = await handOver(owner);
      if (res.ok) return;
      inputOwnerRef.current = previous;
      controller.setOwner(previous);
      setIssue(problem("Controller handoff failed", res.error));
    },
    [controller, handOver],
  );

  const revokeAgentLease = useCallback(() => {
    if (inputOwnerRef.current !== "agent") return;
    void changeInputOwner("human");
  }, [changeInputOwner]);

  const stopAgent = useCallback(() => {
    void client.mcp?.cancelInFlight?.();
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

  const [lastStory, setStory] = useState(NO_WORK);
  const story = followSuggestions(lastStory, { projectId, headRev, proposals });
  if (story !== lastStory) setStory(story);
  const [, checkAgain] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const ends = proposals
      .filter((p) => p.expires_at > 0 && story.offered.includes(p.id))
      .map((p) => p.expires_at * 1000);
    if (ends.length === 0) return;
    const left = Math.min(...ends) - Date.now() + EXPIRY_MARGIN_MS;
    const timer = setTimeout(checkAgain, left);
    return () => clearTimeout(timer);
  }, [proposals, story.offered]);
  const sheetsIn = useSyncExternalStore(controller.subscribe, controller.sheetsIn);
  // One big movement at a time: the new ridge and the lift wait for the sheet to go in.
  const goingIn = story.taken > sheetsIn;
  const shownRev = goingIn ? story.revBefore : headRev;
  const shownSeated = goingIn ? loadedRev === shownRev : seated;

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
    if (!reloadRef) return;
    reloadRef.current = reload;
    return () => {
      reloadRef.current = null;
    };
  }, [reload, reloadRef]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey) return;
      if (e.key.toLowerCase() === "r") {
        e.preventDefault();
        if (!e.repeat) void reload();
      } else if (e.key === "," && canPlay) {
        e.preventDefault();
        if (e.repeat || inDialog()) return;
        const from = document.activeElement;
        controlsReturnRef.current =
          from instanceof HTMLElement && from !== document.body ? from : controlsTriggerRef.current;
        setControlsOpen(true);
      }
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    return () => window.removeEventListener("keydown", onKeyDown, { capture: true });
  }, [canPlay, reload]);

  // Else Controls would open by itself with the next project.
  useEffect(() => {
    if (!canPlay) setControlsOpen(false);
  }, [canPlay]);

  useEffect(() => {
    // Asks the target, since the dialog may have closed by the time the key arrives.
    const isInDialog = ({ target }: Event) => target instanceof Element && target.closest(DIALOG);
    // Held down, it is still the press that closed something else.
    const isStop = (e: KeyboardEvent) => e.key === "Escape" && !e.repeat && !isInDialog(e);
    // Not captured, so whatever has focus gets to use Escape first.
    const onKey = (e: KeyboardEvent) => {
      if (isStop(e) && !e.defaultPrevented) stopAgent();
    };
    // An open tooltip swallows Escape, and must not cost the player the stop.
    const onKeyWithTooltip = (e: KeyboardEvent) => {
      if (isStop(e) && !escapeCloses && document.querySelector(".kb-tooltip")) stopAgent();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keydown", onKeyWithTooltip, { capture: true });
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keydown", onKeyWithTooltip, { capture: true });
    };
  }, [escapeCloses, stopAgent]);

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
      controller.holdKeys("human", keys);
      const sent = await run("emu_input", { keys });
      if (!sent.ok) setIssue(problem(KEY_PROBLEM, sent.error));
      else setIssue((prev) => (prev?.title === KEY_PROBLEM ? null : prev));
      return sent.ok;
    },
    [controller, run],
  );

  const revisions = useMemo<readonly RevisionEntry[]>(
    () =>
      Array.from({ length: shownRev }, (_, i) => ({
        id: `r${i + 1}`,
        index: i + 1,
        provenance: "unknown",
      })),
    [shownRev],
  );

  const saveState = useCallback(async () => {
    const result = await run("emu_save_state", { slot: Number(slot) });
    if (report("State not saved", result)) {
      takePicture();
      onNotify?.({
        title: `Saved to slot ${slot}`,
        description: `Works with ${formatVersionLabel(status?.rev ?? 0)} until Cartridge closes.`,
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
    (pollError ? problem("The emulator isn't responding", { code: "", message: pollError }) : null);
  const alert = shown && (
    <SlimAlert role="alert" tone={shown.tone} title={`${shown.title}.`}>
      {shown.message}
    </SlimAlert>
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
  const picture = art?.projectId === projectId ? art.src : null;
  const waiting = seated ? null : status === null ? "Not loaded yet." : "A newer version is ready.";
  const restartLabel = seated ? "Restart game" : "Load latest version";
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
          inputSuspended={controlsOpen}
          onHumanInput={revokeAgentLease}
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
          <Tooltip content="Next frame">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Next frame"
              disabled={status === null}
              onClick={async () =>
                report(
                  "Couldn't move to the next frame",
                  await control("emu_step_frames", { frames: 1 }),
                )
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
          <ActionTooltip label="Configure controls" shortcut="⌘,">
            <Button
              ref={controlsTriggerRef}
              variant="ghost"
              size="sm"
              onClick={() => {
                controlsReturnRef.current = controlsTriggerRef.current;
                setControlsOpen(true);
              }}
            >
              Controls
            </Button>
          </ActionTooltip>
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
        <PlayController
          motion={controller}
          projectId={projectId}
          owner={inputOwner}
          agentKeys={agentKeys}
          agentReads={agentReads}
          suggestions={story.offered.length}
          taken={story.taken}
          raised={!shownSeated}
          scheme={picture === null ? EMPTY_SCHEME_ID : scheme}
          disabled={status === null}
          onKeys={pressOnScreen}
          onOwnerChange={(owner) => void changeInputOwner(owner)}
        >
          {(dockWidthPx) => (
            <CartridgeDock
              name={project.project.title}
              artSrc={picture}
              scheme={scheme}
              revisions={revisions}
              seated={shownSeated}
              widthPx={dockWidthPx}
              onActivate={onLookInside}
            />
          )}
        </PlayController>
        <div className="emu-deck-foot">
          <div className="emu-dock-meta">
            <output className="emu-note">{[waiting, now].filter(Boolean).join(" ")}</output>
            <p className="emu-hint">
              <kbd className="wb-kbd crt-voice-counts">⌘R</kbd>{" "}
              {status === null
                ? "loads the game"
                : seated
                  ? "restarts"
                  : "loads the latest version"}
            </p>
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
      </div>

      <ControlsModal
        open={controlsOpen}
        onOpenChange={(next) => {
          // Loading a game replaces the button that may have opened this.
          if (!controlsReturnRef.current?.isConnected) {
            controlsReturnRef.current = gameRef.current ?? controlsTriggerRef.current;
          }
          setControlsOpen(next);
        }}
        input={input}
        store={store}
        controllerId={controllerId}
        projectId={projectId}
        onStoreChange={updateStore}
        triggerRef={controlsReturnRef}
      />
    </div>
  );
}
