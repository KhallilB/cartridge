import {
  type KeyboardEvent,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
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
}

export function EmulatorStage({
  gameRef,
  canvasRef,
  running,
  pausedFrame,
  fetchFrame,
  onKeys,
  onPicture,
}: EmulatorStageProps) {
  const [frameError, setFrameError] = useState<string | null>(null);
  const heldRef = useRef(0);
  const refusedRef = useRef(false);
  const picturedRef = useRef(false);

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
  // Switching apps can leave the game focused, so its own blur is not enough.
  useEffect(() => {
    const release = () => hold(0);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("blur", release);
      release();
    };
  }, [hold]);

  const onKeyDown = (e: KeyboardEvent) => {
    // macOS sends no keyup for keys released while Cmd is down.
    if (e.metaKey || e.ctrlKey || e.altKey) return hold(0);
    const bit = keyBit(e.code);
    if (bit === 0) return;
    e.preventDefault();
    hold(heldRef.current | bit);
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
        onKeyDown={onKeyDown}
        onKeyUp={(e) => hold(heldRef.current & ~keyBit(e.code))}
        onBlur={() => hold(0)}
      >
        <canvas ref={canvasRef} width={GBA_WIDTH} height={GBA_HEIGHT} className="emu-canvas" />
      </div>
      {frameError && (
        <p role="alert" className="emu-note">
          No picture: {frameError}
        </p>
      )}
    </div>
  );
}
