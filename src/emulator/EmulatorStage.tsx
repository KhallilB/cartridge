import {
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import type { InputManager } from "../input";
import { parseErrorPayload } from "../ipc/contracts";
import { type FetchFrame, isBlankFrame, paintFrame } from "./frames";
import { GBA_HEIGHT, GBA_WIDTH, KEY_HELP, keyBit } from "./model";

const FRAME_RETRY_MS = 500;

export interface EmulatorStageProps {
  readonly gameRef: RefObject<HTMLDivElement | null>;
  readonly canvasRef: RefObject<HTMLCanvasElement | null>;
  readonly running: boolean;
  /** While paused, each new value repaints once. */
  readonly pausedFrame: unknown;
  readonly fetchFrame: FetchFrame;
  /** Resolves false when the emulator did not take the new mask. */
  readonly onKeys: (mask: number) => Promise<boolean>;
  /** Receives the first frame that is not blank, as a data URL. */
  readonly onPicture: (src: string) => void;
  readonly input?: InputManager;
  readonly projectId?: string | null;
  /** Releases everything and ignores the controls, such as while they are being set up. */
  readonly inputSuspended?: boolean;
  readonly onHumanInput?: () => void;
  readonly overlay?: ReactNode;
}

export function EmulatorStage({
  gameRef,
  canvasRef,
  running,
  pausedFrame,
  fetchFrame,
  onKeys,
  onPicture,
  input,
  projectId = null,
  inputSuspended = false,
  onHumanInput,
  overlay,
}: EmulatorStageProps) {
  const [frameError, setFrameError] = useState<string | null>(null);
  const heldRef = useRef(0);
  const refusedRef = useRef(false);
  const picturedRef = useRef(false);
  const focusedRef = useRef(true);

  const hold = useCallback(
    (mask: number) => {
      // After a refusal the emulator may still hold the old buttons, so send even the same mask.
      if (mask === heldRef.current && !refusedRef.current) return;
      heldRef.current = mask;
      refusedRef.current = false;
      void onKeys(mask).then((taken) => {
        if (!taken) refusedRef.current = true;
      });
    },
    [onKeys],
  );

  const pollInput = useCallback(
    () => (input && !inputSuspended ? input.poll(projectId) : 0),
    [input, inputSuspended, projectId],
  );
  const syncInput = useCallback(() => {
    if (!input || !focusedRef.current) return;
    const mask = pollInput();
    if (mask !== 0) onHumanInput?.();
    hold(mask);
  }, [hold, input, onHumanInput, pollInput]);

  const paint = useCallback(
    async (isActive: () => boolean): Promise<boolean> => {
      try {
        const frame = await fetchFrame();
        const canvas = canvasRef.current;
        const ctx = canvas?.getContext("2d");
        if (!isActive() || !canvas || !ctx) return true;
        paintFrame(ctx, frame);
        if (!picturedRef.current && !isBlankFrame(frame)) {
          picturedRef.current = true;
          onPicture(canvas.toDataURL());
        }
        setFrameError(null);
        return true;
      } catch (err) {
        if (isActive()) setFrameError(parseErrorPayload(err).message);
        return false;
      }
    },
    [canvasRef, fetchFrame, onPicture],
  );

  useEffect(() => {
    if (!input) return;
    let active = true;
    let raf = 0;
    const poll = () => {
      if (!active) return;
      syncInput();
      raf = requestAnimationFrame(poll);
    };
    raf = requestAnimationFrame(poll);
    return () => {
      active = false;
      cancelAnimationFrame(raf);
    };
  }, [input, syncInput]);

  useEffect(() => {
    if (!running) return;
    let active = true;
    let raf = 0;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const tick = async () => {
      const painted = await paint(() => active);
      if (!active) return;
      if (painted) raf = requestAnimationFrame(tick);
      else retry = setTimeout(tick, FRAME_RETRY_MS);
    };
    raf = requestAnimationFrame(tick);
    return () => {
      active = false;
      cancelAnimationFrame(raf);
      clearTimeout(retry);
    };
  }, [paint, running]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: pausedFrame is the repaint trigger.
  useEffect(() => {
    if (running) return;
    let active = true;
    void paint(() => active);
    return () => {
      active = false;
    };
  }, [paint, pausedFrame, running]);

  // Switching apps can leave the game focused, so its own blur is not enough.
  useEffect(() => {
    const release = () => {
      input?.keyboard.clear();
      input?.releaseHotkeys();
      hold(0);
    };
    const onBlur = () => {
      focusedRef.current = false;
      release();
    };
    const onFocus = () => {
      focusedRef.current = true;
    };
    if (input) input.gamepad.onDisconnect = syncInput;
    window.addEventListener("blur", onBlur);
    window.addEventListener("focus", onFocus);
    return () => {
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("focus", onFocus);
      if (input?.gamepad.onDisconnect === syncInput) input.gamepad.onDisconnect = undefined;
      release();
    };
  }, [hold, input, syncInput]);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape") onHumanInput?.();
    // macOS sends no keyup for keys released while Cmd is down.
    if (e.metaKey || e.ctrlKey || e.altKey) {
      input?.keyboard.clear();
      return hold(pollInput());
    }
    if (input) {
      if (!input.isBoundKey(projectId, e.code)) return;
      e.preventDefault();
      input.keyboard.keyDown(e.code);
      return syncInput();
    }
    const bit = keyBit(e.code);
    if (bit === 0) return;
    e.preventDefault();
    hold(heldRef.current | bit);
  };

  const onKeyUp = (e: KeyboardEvent) => {
    if (input) {
      input.keyboard.keyUp(e.code);
      return syncInput();
    }
    hold(heldRef.current & ~keyBit(e.code));
  };

  return (
    <div className="emu-stage">
      <div
        ref={gameRef}
        className="emu-game"
        role="application"
        aria-label={`Game screen. ${KEY_HELP}`}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: the game takes the keyboard while focused.
        tabIndex={0}
        onPointerDown={() => onHumanInput?.()}
        onKeyDown={onKeyDown}
        onKeyUp={onKeyUp}
        onBlur={() => {
          input?.keyboard.clear();
          hold(pollInput());
        }}
      >
        <canvas ref={canvasRef} width={GBA_WIDTH} height={GBA_HEIGHT} className="emu-canvas" />
        {overlay}
      </div>
      {frameError && (
        <p role="alert" className="emu-note">
          No picture: {frameError}
        </p>
      )}
    </div>
  );
}
