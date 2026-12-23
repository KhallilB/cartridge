import { Button } from "@kb.ui/react";
import {
  type PointerEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { prefersReducedMotion } from "../../ui/motionPreference";
import { type SchemeId, computeSchemePalette, formatOklch } from "../../ui/schemes";
import type { InputOwner } from "../model";
import { type ControllerRenderer, createControllerRenderer } from "./controllerShader";
import { FORCED_INK, drawFlatController, schemeInk } from "./flatController";
import { GLYPH_FONT } from "./glyphs";
import { OWNER_KEY, SCENE, describeKeys, hitTest, otherOwner, toScene } from "./layout";
import type { ControllerMotion } from "./motion";
import { createSharpness } from "./sharpness";
import "./controller.css";

const DEFAULT_WIDTH_PX = 394;
/** The dock's width as a share of the picture, so its rail sits on the traces. */
const DOCK_SHARE = 0.246;
/** The game reads buttons once a frame and can miss a shorter press. */
const SHORTEST_PRESS_MS = 80;
const SMOOTHING_FRAMES = 12;
const MOVING_BLEND = 0.5;

const PLAYING: Readonly<Record<InputOwner, string>> = {
  human: "You're playing",
  agent: "Agent is playing",
};

export interface PlayControllerProps {
  readonly motion: ControllerMotion;
  readonly projectId?: string | null;
  readonly owner: InputOwner;
  readonly agentKeys: number;
  /** Records the agent has read in this turn. */
  readonly agentReads?: number;
  /** Suggestions the player could approve now. */
  readonly suggestions?: number;
  /** Approvals so far; one more sends a sheet into the cartridge. */
  readonly taken?: number;
  /** The cartridge stands higher in its dock while a newer version waits to be loaded. */
  readonly raised?: boolean;
  readonly scheme: SchemeId;
  /** No game is loaded, so there is nothing to press or hand over. */
  readonly disabled?: boolean;
  /** The buttons held on the picture itself, as a GBA key mask. */
  readonly onKeys: (mask: number) => void;
  readonly onOwnerChange: (owner: InputOwner) => void;
  /** Draws the cartridge's dock at this width, on top of the traces. */
  readonly children: (dockWidthPx: number) => ReactNode;
}

interface Press {
  readonly key: number;
  readonly at: number;
}

/** One pointer holding the round key or the body. */
interface Grip {
  readonly pointerId: number;
  readonly onRoundKey: boolean;
  readonly startX: number;
  dragged: boolean;
}

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

const forcedColors = () => window.matchMedia?.("(forced-colors: active)").matches ?? false;

/** Draws only while something moves, then a few more frames to smooth the edges. */
function usePicture(motion: ControllerMotion, scheme: SchemeId, widthPx: number) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const dockRef = useRef<HTMLDivElement | null>(null);
  const redrawRef = useRef<() => void>(() => {});
  const lookRef = useRef({ scheme, widthPx });
  lookRef.current = { scheme, widthPx };

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let renderer: ControllerRenderer | null = null;
    let raf = 0;
    let last: number | null = null;
    let still = 0;
    const sharpness = createSharpness();
    /** The last picture is out of date, so none of it may show through the next one. */
    let stale = true;

    const wake = () => {
      still = 0;
      if (raf === 0) raf = requestAnimationFrame(tick);
    };
    const redraw = () => {
      stale = true;
      wake();
    };
    const setRenderer = (next: ControllerRenderer | null) => {
      renderer?.dispose();
      renderer = next;
      canvas.dataset.flat = String(next === null);
      redraw();
    };
    const fit = (scale: number) => {
      const ratio = Math.min(window.devicePixelRatio || 1, 2) * scale;
      const width = Math.round(lookRef.current.widthPx * ratio);
      const height = Math.round(width / SCENE.aspect);
      if (canvas.width === width && canvas.height === height) return false;
      canvas.width = width;
      canvas.height = height;
      return true;
    };
    const tick = (now: number) => {
      raf = 0;
      const dt = last === null ? 1 / 60 : Math.min(0.05, (now - last) / 1000);
      last = now;
      const reduced = prefersReducedMotion();
      const moving = motion.advance(dt, reduced);
      still = moving ? 0 : still + 1;
      if (moving) sharpness.frame(dt);
      else sharpness.rest();
      const pose = motion.pose();
      const current = lookRef.current;
      const resized = fit(moving ? sharpness.scale() : 1);
      if (resized || (reduced && still === 1)) stale = true;
      if (renderer) {
        const blend = stale ? 1 : moving ? MOVING_BLEND : 1 / (still + 1);
        renderer.draw({ pose, scheme: current.scheme, reduced, blend });
        stale = false;
      } else {
        const { body, film } = computeSchemePalette(current.scheme);
        const ink = forcedColors() ? FORCED_INK : schemeInk(formatOklch(body), formatOklch(film));
        drawFlatController(canvas, pose, ink);
      }
      if (dockRef.current) {
        const drop = (pose.dockDip * current.widthPx) / (SCENE.halfWidth * 2);
        dockRef.current.style.transform = drop === 0 ? "" : `translateY(${drop.toFixed(2)}px)`;
      }
      if (moving || (renderer && still < SMOOTHING_FRAMES)) raf = requestAnimationFrame(tick);
      else last = null;
    };

    setRenderer(forcedColors() ? null : createControllerRenderer(canvas, () => setRenderer(null)));
    redrawRef.current = redraw;
    motion.onWake = wake;
    let mounted = true;
    void document.fonts?.load(GLYPH_FONT).then(() => {
      if (!mounted) return;
      renderer?.refreshGlyphs();
      redraw();
    });
    return () => {
      mounted = false;
      motion.onWake = null;
      cancelAnimationFrame(raf);
      renderer?.dispose();
    };
  }, [motion]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new colour or size needs a new picture.
  useEffect(() => redrawRef.current(), [scheme, widthPx]);
  return { canvasRef, dockRef };
}

export function PlayController({
  motion,
  projectId = null,
  owner,
  agentKeys,
  agentReads = 0,
  suggestions = 0,
  taken = 0,
  raised = false,
  scheme,
  disabled = false,
  onKeys,
  onOwnerChange,
  children,
}: PlayControllerProps) {
  const [widthPx, setWidthPx] = useState(DEFAULT_WIDTH_PX);
  const sceneRef = useRef<HTMLDivElement | null>(null);
  const { canvasRef, dockRef } = usePicture(motion, scheme, widthPx);
  const presses = useRef(new Map<number, Press>());
  const holding = useRef<Grip | null>(null);
  const held = useSyncExternalStore(motion.subscribe, motion.held);

  useLayoutEffect(() => {
    const scene = sceneRef.current;
    if (!scene || typeof ResizeObserver === "undefined") return;
    const measure = () => scene.clientWidth > 0 && setWidthPx(scene.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scene);
    return () => observer.disconnect();
  }, []);

  // The motion outlives this view, so a drag must not stay open in it.
  useEffect(() => () => motion.cancelDrag(), [motion]);
  // Only a change counts: a press takes over before the owner here catches up.
  useEffect(() => motion.setOwner(owner), [motion, owner]);
  useEffect(() => motion.holdKeys("agent", agentKeys), [agentKeys, motion]);
  const waiting = suggestions > 0;
  useEffect(
    () => motion.showWork({ projectId, reads: agentReads, waiting, taken, raised }),
    [agentReads, motion, projectId, raised, taken, waiting],
  );

  const sendPresses = useCallback(() => {
    let mask = 0;
    for (const { key } of presses.current.values()) mask |= 1 << key;
    onKeys(mask);
  }, [onKeys]);

  const pointAt = (e: PointerEvent<HTMLCanvasElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const flat = e.currentTarget.dataset.flat === "true";
    return toScene((e.clientX - box.left) / box.width, (e.clientY - box.top) / box.height, flat);
  };

  const onPointerDown = (e: PointerEvent<HTMLCanvasElement>) => {
    // macOS opens a menu on Ctrl+click and may never report the release.
    if (disabled || e.button > 0 || e.ctrlKey) return;
    const point = pointAt(e);
    const hit = hitTest(point);
    if (!hit) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    if (hit.kind === "key" && hit.key !== OWNER_KEY) {
      presses.current.set(e.pointerId, { key: hit.key, at: performance.now() });
      return sendPresses();
    }
    if (holding.current) return;
    const onRoundKey = hit.kind === "key";
    holding.current = { pointerId: e.pointerId, onRoundKey, startX: point.x, dragged: false };
    if (onRoundKey) motion.pressOwnerKey(true);
  };

  const onPointerMove = (e: PointerEvent<HTMLCanvasElement>) => {
    const point = pointAt(e);
    const grip = holding.current;
    if (!grip) {
      const hit = disabled ? null : hitTest(point);
      e.currentTarget.style.cursor = !hit ? "" : hit.kind === "key" ? "pointer" : "grab";
      return;
    }
    if (grip.pointerId !== e.pointerId) return;
    if (!grip.dragged) {
      if (Math.abs(point.x - grip.startX) < 0.06) return;
      grip.dragged = true;
      motion.grab(grip.startX, e.timeStamp);
      e.currentTarget.style.cursor = "grabbing";
    }
    motion.drag(point.x, e.timeStamp);
  };

  const onPointerEnd = (e: PointerEvent<HTMLCanvasElement>) => {
    const press = presses.current.get(e.pointerId);
    if (press) {
      const release = () => {
        if (presses.current.get(e.pointerId) !== press) return;
        presses.current.delete(e.pointerId);
        sendPresses();
      };
      const left = SHORTEST_PRESS_MS - (performance.now() - press.at);
      if (left > 0) setTimeout(release, left);
      else release();
      return;
    }
    const grip = holding.current;
    if (grip?.pointerId !== e.pointerId) return;
    holding.current = null;
    e.currentTarget.style.cursor = "";
    motion.pressOwnerKey(false);
    if (e.type === "pointercancel") return motion.cancelDrag();
    if (grip.dragged) {
      const next = motion.letGo();
      if (next !== owner) onOwnerChange(next);
    } else if (grip.onRoundKey) onOwnerChange(otherOwner(owner));
  };

  const work = waiting
    ? `${count(suggestions, "suggestion")} waiting`
    : agentReads > 0
      ? `Agent has read ${count(agentReads, "record")}`
      : "";

  return (
    <section aria-label="Controller" className="emu-controller">
      <div ref={sceneRef} className="emu-controller-scene">
        <canvas
          ref={canvasRef}
          className="emu-controller-picture"
          data-testid="controller-picture"
          // Keeps the keyboard with the game while the pointer presses buttons.
          onMouseDown={(e) => e.preventDefault()}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerEnd}
          onPointerCancel={onPointerEnd}
        />
        <div ref={dockRef} className="emu-controller-dock">
          {children(Math.round(widthPx * DOCK_SHARE))}
        </div>
        {work && <p className="emu-controller-work crt-voice-counts">{work}</p>}
      </div>
      <div className="emu-controller-words">
        <p>
          <output className="crt-voice-names">
            {disabled ? "No game loaded" : PLAYING[owner]}
          </output>
          <span className="crt-voice-counts">
            {disabled ? "" : describeKeys(held) || "Nothing pressed"}
          </span>
        </p>
        <Button
          variant="secondary"
          size="sm"
          disabled={disabled}
          onClick={() => onOwnerChange(otherOwner(owner))}
        >
          {owner === "human" ? "Let agent play" : "Take back"}
        </Button>
      </div>
    </section>
  );
}
