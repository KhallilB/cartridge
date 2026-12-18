import { type CSSProperties, useEffect, useMemo, useRef, useState } from "react";
import { createWebGL2CartridgeRenderer } from "../cast/castShader";
import {
  type CartridgeRendererFactory,
  type CartridgeRendererPort,
  type CartridgeRibSpec,
  type CastRenderMode,
  resolveCastPaletteRgb,
} from "../cast/types";
import {
  EMPTY_SCHEME_ID,
  SCHEMES,
  type SchemeId,
  computeSchemePalette,
  oklchToLinearSrgb,
  schemeToCssVars,
} from "../schemes";
import { SPRINGS, type SpringState, stepSpring } from "../springs";
import { CoreSample } from "./CoreSample";
import { CANONICAL_METAL_RGB } from "./dockShader";
import {
  CARTRIDGE_BOX,
  type RevisionEntry,
  buildCartridgeOutlinePath,
  computeCoreSampleRidges,
  computeDetailVisibility,
} from "./geometry";
import "./cartridge.css";

let activeCartridgeInstances = 0;

export function resetActiveCartridgeCountForTests(): void {
  activeCartridgeInstances = 0;
}

export interface CartridgeObjectProps {
  readonly name: string;
  readonly artSrc: string | null;
  readonly scheme: SchemeId;
  readonly revisions: readonly RevisionEntry[];
  readonly seated?: boolean;
  readonly widthPx?: number;
  readonly stageWidthPx?: number;
  readonly stageHeightPx?: number;
  readonly centerYPx?: number;
  readonly floorPx?: number;
  readonly liveProgress?: number;
  readonly rendererFactory?: CartridgeRendererFactory;
  readonly className?: string;
}

const clamp01 = (v: number): number => Math.min(1, Math.max(0, v));
const CONTACT_OFFSETS_X: readonly number[] = Array.from({ length: 13 }, (_, i) => 6.75 + i * 4.5);
const prefersReducedMotion = (): boolean =>
  typeof window !== "undefined" &&
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export function CartridgeObject({
  name,
  artSrc,
  scheme,
  revisions,
  seated = true,
  widthPx = CARTRIDGE_BOX.width,
  stageWidthPx,
  stageHeightPx,
  centerYPx,
  floorPx,
  liveProgress,
  rendererFactory = createWebGL2CartridgeRenderer,
  className,
}: CartridgeObjectProps) {
  // Register in commit phase so keyed swaps clean up the prior cartridge before mounting the next.
  useEffect(() => {
    if (activeCartridgeInstances >= 1) {
      throw new Error(
        "Only one CartridgeObject may be mounted at a time (one-cartridge-on-screen rule).",
      );
    }
    activeCartridgeInstances += 1;
    return () => {
      activeCartridgeInstances = Math.max(0, activeCartridgeInstances - 1);
    };
  }, []);

  const effectiveScheme: SchemeId = artSrc === null ? EMPTY_SCHEME_ID : scheme;
  const safeW = Math.max(48, widthPx);
  const safeH = Math.round((safeW * CARTRIDGE_BOX.height) / CARTRIDGE_BOX.width);
  const detail = useMemo(() => computeDetailVisibility(safeW), [safeW]);
  const ridges = useMemo(
    () => computeCoreSampleRidges(revisions, effectiveScheme),
    [effectiveScheme, revisions],
  );
  const palette = useMemo(() => computeSchemePalette(effectiveScheme), [effectiveScheme]);
  const paletteRgb = useMemo(() => resolveCastPaletteRgb(palette), [palette]);
  const metalRgb = CANONICAL_METAL_RGB[SCHEMES[effectiveScheme].metal];
  const ribSpecs = useMemo<readonly CartridgeRibSpec[]>(
    () =>
      ridges.map((r) => {
        const [rr, rg, rb] = oklchToLinearSrgb(r.color.l, r.color.c, r.color.h);
        return {
          filmRgb: [clamp01(rr), clamp01(rg), clamp01(rb)] as const,
          agent: r.provenance === "agent",
        };
      }),
    [ridges],
  );

  const canvasW = stageWidthPx ?? Math.round(safeW + 24);
  const canvasH = stageHeightPx ?? Math.round(safeH + 24);
  const cx = canvasW / 2;
  const cy = centerYPx ?? canvasH / 2;
  const halfW = safeW / 2;
  const scale = halfW / 96;

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const factoryRef = useRef(rendererFactory);
  factoryRef.current = rendererFactory;
  const rendererRef = useRef<CartridgeRendererPort | null>(null);
  const [mode, setMode] = useState<CastRenderMode>("flat");
  const [artImage, setArtImage] = useState<HTMLImageElement | null>(null);
  const [pointer, setPointer] = useState<readonly [number, number]>([0.5, 0.5]);
  const [ribShift, setRibShift] = useState(0);
  const revSpringRef = useRef<SpringState>({
    value: revisions.length,
    velocity: 0,
    settled: true,
  });

  useEffect(() => {
    const target = revisions.length;
    if (prefersReducedMotion()) {
      revSpringRef.current = stepSpring(revSpringRef.current, target, SPRINGS.settle, 0, true);
      setRibShift(0);
      return;
    }
    if (revSpringRef.current.value === target && revSpringRef.current.settled) return;
    let rafId: number | null = null;
    let lastTs: number | null = null;
    const tick = (ts: number) => {
      rafId = null;
      const dt = lastTs === null ? 1 / 60 : Math.min(0.05, (ts - lastTs) / 1000);
      lastTs = ts;
      const next = stepSpring(revSpringRef.current, target, SPRINGS.settle, dt, false);
      revSpringRef.current = next;
      setRibShift(next.settled ? 0 : Math.max(0, Math.ceil(next.value - 0.001) - next.value));
      if (!next.settled) rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);
    return () => {
      if (rafId !== null) window.cancelAnimationFrame(rafId);
    };
  }, [revisions.length]);

  useEffect(() => {
    if (!artSrc) {
      setArtImage(null);
      return;
    }
    const img = new Image();
    let cancelled = false;
    img.onload = () => {
      if (!cancelled) setArtImage(img);
    };
    img.onerror = () => {
      if (!cancelled) setArtImage(null);
    };
    img.src = artSrc;
    return () => {
      cancelled = true;
      img.onload = null;
      img.onerror = null;
    };
  }, [artSrc]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = factoryRef.current();
    const ok = renderer.mount(canvas, () => setMode("flat"));
    if (!ok) {
      renderer.dispose();
      setMode("flat");
      return;
    }
    rendererRef.current = renderer;
    setMode("webgl2");
    return () => {
      renderer.dispose();
      rendererRef.current = null;
    };
  }, []);

  useEffect(() => {
    const renderer = rendererRef.current;
    const canvas = canvasRef.current;
    if (mode !== "webgl2" || !renderer || !canvas) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const darkTheme = canvas.closest?.("[data-theme]")?.getAttribute("data-theme") !== "light";
    renderer.resize(canvasW, canvasH, dpr);
    renderer.render({
      width: canvasW,
      height: canvasH,
      dpr,
      cx,
      cy,
      halfWidth: halfW,
      radius: 8,
      darkTheme,
      live: liveProgress ?? (seated ? 1 : 0),
      press: 0,
      point: pointer,
      floor: floorPx,
      filmRgb: paletteRgb.film,
      bodyRgb: paletteRgb.body,
      deepRgb: paletteRgb.deep,
      metalRgb,
      ribs: ribSpecs,
      ribShift,
      art: artImage
        ? {
            source: artImage,
            on: 1,
            x: cx - 60 * scale,
            y: cy - 56 * scale,
            w: 120 * scale,
            h: 80 * scale,
          }
        : null,
    });
  }, [
    artImage,
    canvasH,
    canvasW,
    cx,
    cy,
    floorPx,
    halfW,
    liveProgress,
    metalRgb,
    mode,
    paletteRgb,
    pointer,
    ribShift,
    ribSpecs,
    scale,
    seated,
  ]);

  const userCount = ridges.filter((r) => r.provenance === "user").length;
  const agentCount = ridges.length - userCount;
  const a11ySummary = `${name} cartridge — ${artSrc ? "art loaded" : "Smoke empty state"}, ${seated ? "seated" : "unseated"}, ${ridges.length} visible revisions (${userCount} user, ${agentCount} agent)`;

  const vars: CSSProperties = {
    ...schemeToCssVars(effectiveScheme),
    width: `${canvasW}px`,
    height: `${canvasH}px`,
  };

  return (
    <div
      className={className ? `crt-cartridge ${className}` : "crt-cartridge"}
      data-scheme={effectiveScheme}
      data-seated={seated ? "true" : "false"}
      data-render-mode={mode}
      style={vars}
      onPointerMove={(e) => {
        const rect = e.currentTarget.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          setPointer([(e.clientX - rect.left) / rect.width, (e.clientY - rect.top) / rect.height]);
        }
      }}
      onPointerLeave={() => setPointer([0.5, 0.5])}
    >
      <span className="crt-sr-only">{a11ySummary}</span>
      <canvas
        ref={canvasRef}
        className="crt-cartridge-canvas"
        style={{ width: `${canvasW}px`, height: `${canvasH}px` }}
      />
      {mode === "flat" && (
        <div
          className="crt-cartridge-flat"
          style={{
            width: `${safeW}px`,
            height: `${safeH}px`,
            left: `${cx - safeW / 2}px`,
            top: `${cy - safeH / 2}px`,
          }}
        >
          <svg
            className="crt-cartridge-silhouette"
            viewBox={`0 0 ${CARTRIDGE_BOX.width} ${CARTRIDGE_BOX.height}`}
            aria-hidden="true"
          >
            <path d={buildCartridgeOutlinePath()} className="crt-cartridge-shell-fill" />
            <g className="crt-cartridge-contacts" data-visible={!seated ? "true" : "false"}>
              {CONTACT_OFFSETS_X.map((dx) => (
                <g key={dx}>
                  <rect
                    x={96 - dx - 1.35}
                    y={109}
                    width={2.7}
                    height={10}
                    rx={0.9}
                    className="crt-cartridge-contact"
                  />
                  <rect
                    x={96 + dx - 1.35}
                    y={109}
                    width={2.7}
                    height={10}
                    rx={0.9}
                    className="crt-cartridge-contact"
                  />
                </g>
              ))}
            </g>
          </svg>
          <div className="crt-cartridge-stage">
            <CoreSample side="left" ridges={ridges} showFineDetail={detail.fineCuts > 0} />
            <div className="crt-cartridge-window">
              {artSrc ? (
                <img src={artSrc} alt={`${name} cartridge art`} className="crt-cartridge-art" />
              ) : (
                <span className="crt-cartridge-empty crt-voice-reads">No art loaded</span>
              )}
            </div>
            <CoreSample side="right" ridges={ridges} showFineDetail={detail.fineCuts > 0} />
          </div>
        </div>
      )}
    </div>
  );
}
