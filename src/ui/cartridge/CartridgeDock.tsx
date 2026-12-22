import {
  type CSSProperties,
  type KeyboardEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createWebGL2CartridgeRenderer } from "../cast/castShader";
import type { CartridgeRendererFactory, CastRenderMode } from "../cast/types";
import { EMPTY_SCHEME_ID, type SchemeId, computeSchemePalette, schemeToCssVars } from "../schemes";
import { SPRINGS, type SpringState, stepSpring } from "../springs";
import { CartridgeObject } from "./CartridgeObject";
import {
  type DockRendererFactory,
  type DockRendererPort,
  computeDockDip,
  createWebGL2DockRenderer,
  resolveDockPaletteRgb,
} from "./dockShader";
import { CARTRIDGE_BOX, type RevisionEntry } from "./geometry";
import "./dock.css";

export interface CartridgeDockProps {
  readonly name: string;
  readonly artSrc: string | null;
  readonly scheme: SchemeId;
  readonly revisions: readonly RevisionEntry[];
  readonly seated: boolean;
  readonly widthPx?: number;
  readonly onActivate?: () => void;
  readonly dockRendererFactory?: DockRendererFactory;
  readonly cartridgeRendererFactory?: CartridgeRendererFactory;
  readonly className?: string;
}

const getReducedMotion = (): boolean =>
  typeof window !== "undefined" &&
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export function CartridgeDock({
  name,
  artSrc,
  scheme,
  revisions,
  seated,
  widthPx = CARTRIDGE_BOX.width,
  onActivate,
  dockRendererFactory = createWebGL2DockRenderer,
  cartridgeRendererFactory = createWebGL2CartridgeRenderer,
  className,
}: CartridgeDockProps) {
  const effectiveScheme: SchemeId = artSrc === null ? EMPTY_SCHEME_ID : scheme;
  const k = Math.max(0.25, widthPx / CARTRIDGE_BOX.width);
  const stageW = Math.round(260 * k);
  const stageH = Math.round(196 * k);
  const floorPx = Math.round(148 * k);
  const dockW = Math.round(260 * k);
  const dockH = Math.round(90 * k);
  const dockTop = Math.round(floorPx - 40 * k);

  const targetSeat = seated ? 2 : 1;
  const [reducedMotion, setReducedMotion] = useState(getReducedMotion);
  const [seatVal, setSeatVal] = useState(targetSeat);
  const [mode, setMode] = useState<CastRenderMode>("flat");

  const backCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const frontCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const backRendererRef = useRef<DockRendererPort | null>(null);
  const frontRendererRef = useRef<DockRendererPort | null>(null);
  const dockFactoryRef = useRef(dockRendererFactory);
  dockFactoryRef.current = dockRendererFactory;

  const seatSpringRef = useRef<SpringState>({ value: targetSeat, velocity: 0, settled: true });
  const targetSeatRef = useRef(targetSeat);
  targetSeatRef.current = targetSeat;

  const paletteRgb = useMemo(
    () => resolveDockPaletteRgb(computeSchemePalette(effectiveScheme)),
    [effectiveScheme],
  );

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = () => setReducedMotion(mq.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    const backEl = backCanvasRef.current;
    const frontEl = frontCanvasRef.current;
    if (!backEl || !frontEl) return;
    const backR = dockFactoryRef.current();
    const frontR = dockFactoryRef.current();
    const onLost = () => setMode("flat");
    const okBack = backR.mount(backEl, onLost);
    const okFront = okBack && frontR.mount(frontEl, onLost);
    if (!okFront) {
      backR.dispose();
      frontR.dispose();
      setMode("flat");
      return;
    }
    backRendererRef.current = backR;
    frontRendererRef.current = frontR;
    setMode("webgl2");
    return () => {
      backR.dispose();
      frontR.dispose();
      backRendererRef.current = null;
      frontRendererRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (reducedMotion) {
      seatSpringRef.current = stepSpring(seatSpringRef.current, targetSeat, SPRINGS.land, 0, true);
      setSeatVal(targetSeat);
      return;
    }
    let rafId: number | null = null;
    let lastTs: number | null = null;
    const tick = (ts: number) => {
      rafId = null;
      const dt = lastTs === null ? 1 / 60 : Math.min(0.05, (ts - lastTs) / 1000);
      lastTs = ts;
      const next = stepSpring(
        seatSpringRef.current,
        targetSeatRef.current,
        SPRINGS.land,
        dt,
        false,
      );
      seatSpringRef.current = next;
      setSeatVal(next.value);
      if (!next.settled) {
        rafId = requestAnimationFrame(tick);
      }
    };
    if (seatSpringRef.current.value !== targetSeat || !seatSpringRef.current.settled) {
      rafId = requestAnimationFrame(tick);
    }
    return () => {
      if (rafId !== null) cancelAnimationFrame(rafId);
    };
  }, [reducedMotion, targetSeat]);

  useEffect(() => {
    const backR = backRendererRef.current;
    const frontR = frontRendererRef.current;
    const frontEl = frontCanvasRef.current;
    if (mode !== "webgl2" || !backR || !frontR || !frontEl) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const darkTheme = frontEl.closest?.("[data-theme]")?.getAttribute("data-theme") !== "light";
    const dip = computeDockDip(seatVal, 0);
    backR.resize(dockW, dockH, dpr);
    frontR.resize(dockW, dockH, dpr);
    const base = {
      width: dockW,
      height: dockH,
      scale: k,
      dpr,
      seat: seatVal,
      dip,
      darkTheme,
      filmRgb: paletteRgb.film,
      bodyRgb: paletteRgb.body,
      metalRgb: paletteRgb.metal,
    };
    backR.render({ ...base, front: false });
    frontR.render({ ...base, front: true });
  }, [dockH, dockW, k, mode, paletteRgb, seatVal]);

  const seatUnit = Math.min(1, Math.max(0, seatVal - 1));
  const cartCy = floorPx - (60 - 17 * seatUnit) * k;

  const handleKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onActivate?.();
    }
  };

  const statusText = seated ? "Latest version loaded" : "Latest version not loaded";
  const versions = `${revisions.length} saved ${revisions.length === 1 ? "version" : "versions"}`;
  const vars: CSSProperties = {
    ...schemeToCssVars(effectiveScheme),
    width: `${stageW}px`,
    height: `${stageH}px`,
  };

  return (
    <button
      type="button"
      className={className ? `crt-dock-btn ${className}` : "crt-dock-btn"}
      data-seated={seated ? "true" : "false"}
      data-render-mode={mode}
      aria-haspopup="dialog"
      aria-label={`Look inside ${name}. ${statusText}, ${versions}`}
      style={vars}
      onClick={onActivate}
      onKeyDown={handleKeyDown}
    >
      <canvas
        ref={backCanvasRef}
        className="crt-dock-layer crt-dock-layer--back"
        style={{ left: 0, top: `${dockTop}px`, width: `${dockW}px`, height: `${dockH}px` }}
      />
      <CartridgeObject
        name={name}
        artSrc={artSrc}
        scheme={scheme}
        revisions={revisions}
        seated={seated}
        widthPx={widthPx}
        stageWidthPx={stageW}
        stageHeightPx={stageH}
        centerYPx={cartCy}
        floorPx={floorPx}
        liveProgress={seatUnit}
        rendererFactory={cartridgeRendererFactory}
        className="crt-dock-cartridge"
      />
      <canvas
        ref={frontCanvasRef}
        className="crt-dock-layer crt-dock-layer--front"
        style={{ left: 0, top: `${dockTop}px`, width: `${dockW}px`, height: `${dockH}px` }}
      />
      {mode === "flat" && (
        <span
          className="crt-dock-flat-rail"
          style={{ top: `${floorPx - Math.round(8 * k)}px`, height: `${Math.round(32 * k)}px` }}
        />
      )}
    </button>
  );
}
