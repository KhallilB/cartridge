import {
  type PointerEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  DEFAULT_SCHEME_ID,
  type SchemeId,
  computeSchemePalette,
  parseSchemeId,
  schemeToCssVars,
} from "../schemes";
import { SPRINGS, type SpringState, stepSpring } from "../springs";
import { createWebGL2CastRenderer } from "./castShader";
import {
  type CastMaterialState,
  type CastRenderMode,
  type CastRendererFactory,
  type CastRendererPort,
  DEFAULT_LIGHT_DIR,
  STATE_FILL_TARGET,
  resolveCastPaletteRgb,
} from "./types";
import "./cast.css";

export interface CastSurfaceProps {
  readonly state: CastMaterialState;
  readonly scheme?: SchemeId;
  readonly interactive?: boolean;
  readonly rendererFactory?: CastRendererFactory;
  readonly className?: string;
  readonly children?: ReactNode;
}

const getReducedMotion = (): boolean =>
  typeof window !== "undefined" &&
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export function CastSurface({
  state,
  scheme,
  interactive = false,
  rendererFactory = createWebGL2CastRenderer,
  className,
  children,
}: CastSurfaceProps) {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const factoryRef = useRef(rendererFactory);
  factoryRef.current = rendererFactory;

  const rendererRef = useRef<CastRendererPort | null>(null);
  const rafRef = useRef<number | null>(null);
  const lastTsRef = useRef<number | null>(null);
  const fillTargetRef = useRef(STATE_FILL_TARGET[state]);
  fillTargetRef.current = STATE_FILL_TARGET[state];

  const fillRef = useRef<SpringState>({
    value: STATE_FILL_TARGET[state],
    velocity: 0,
    settled: true,
  });
  const pressRef = useRef<SpringState>({ value: 0, velocity: 0, settled: true });
  const pressTargetRef = useRef(0);
  const lightRef = useRef<readonly [number, number]>(DEFAULT_LIGHT_DIR);

  const [mode, setMode] = useState<CastRenderMode>("flat");
  const [reducedMotion, setReducedMotion] = useState<boolean>(getReducedMotion);
  const [inheritedScheme, setInheritedScheme] = useState<SchemeId>(DEFAULT_SCHEME_ID);
  const effectiveScheme = scheme ?? inheritedScheme;
  const paletteRgb = useMemo(
    () => resolveCastPaletteRgb(computeSchemePalette(effectiveScheme)),
    [effectiveScheme],
  );

  const paint = useCallback(() => {
    rendererRef.current?.render({
      state,
      fillProgress: fillRef.current.value,
      pressProgress: pressRef.current.value,
      lightDir: lightRef.current,
      filmRgb: paletteRgb.film,
      bodyRgb: paletteRgb.body,
      deepRgb: paletteRgb.deep,
      reducedMotion,
    });
  }, [paletteRgb, reducedMotion, state]);

  const paintRef = useRef(paint);
  paintRef.current = paint;

  const kickLoop = useCallback(() => {
    if (mode !== "webgl2" || !rendererRef.current) return;
    if (reducedMotion) {
      fillRef.current = stepSpring(fillRef.current, fillTargetRef.current, SPRINGS.settle, 0, true);
      pressRef.current = stepSpring(
        pressRef.current,
        pressTargetRef.current,
        SPRINGS.press,
        0,
        true,
      );
      paint();
      return;
    }
    const needFill = fillRef.current.value !== fillTargetRef.current || !fillRef.current.settled;
    const needPress =
      pressRef.current.value !== pressTargetRef.current || !pressRef.current.settled;
    if (!needFill && !needPress) {
      paint();
      return;
    }
    if (rafRef.current !== null) return;
    lastTsRef.current = null;
    const tick = (ts: number): void => {
      rafRef.current = null;
      const dt = lastTsRef.current === null ? 1 / 60 : (ts - lastTsRef.current) / 1000;
      lastTsRef.current = ts;
      const target = fillTargetRef.current;
      const cfg = target > fillRef.current.value ? SPRINGS.settle : SPRINGS.arrive;
      fillRef.current = stepSpring(fillRef.current, target, cfg, dt, false);
      pressRef.current = stepSpring(
        pressRef.current,
        pressTargetRef.current,
        SPRINGS.press,
        dt,
        false,
      );
      paintRef.current();
      if (!fillRef.current.settled || !pressRef.current.settled) {
        rafRef.current = window.requestAnimationFrame(tick);
      }
    };
    rafRef.current = window.requestAnimationFrame(tick);
  }, [mode, paint, reducedMotion]);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = (e: MediaQueryListEvent): void => setReducedMotion(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    const root = rootRef.current;
    if (!canvas) return;
    const port = factoryRef.current();
    const ok = port.mount(canvas, () => {
      if (rafRef.current !== null) window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
      setMode("flat");
    });
    if (!ok) {
      port.dispose();
      setMode("flat");
      return;
    }
    rendererRef.current = port;
    setMode("webgl2");
    const syncSize = (): void => {
      const r = root?.getBoundingClientRect();
      port.resize(r?.width || 1, r?.height || 1, window.devicePixelRatio || 1);
      paintRef.current();
    };
    syncSize();
    const obs = root && typeof ResizeObserver !== "undefined" ? new ResizeObserver(syncSize) : null;
    if (root) obs?.observe(root);
    return () => {
      obs?.disconnect();
      if (rafRef.current !== null) window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
      port.dispose();
      rendererRef.current = null;
    };
  }, []);

  useEffect(() => {
    const root = rootRef.current;
    if (!root || scheme !== undefined) return;
    const host = root.closest("[data-scheme]");
    const sync = (): void => setInheritedScheme(parseSchemeId(host?.getAttribute("data-scheme")));
    sync();
    if (!host || typeof MutationObserver === "undefined") return;
    const obs = new MutationObserver(sync);
    obs.observe(host, { attributes: true, attributeFilter: ["data-scheme"] });
    return () => obs.disconnect();
  }, [scheme]);

  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    for (const [k, v] of Object.entries(schemeToCssVars(effectiveScheme))) {
      root.style.setProperty(k, v);
    }
  }, [effectiveScheme]);

  useEffect(() => {
    kickLoop();
  }, [kickLoop]);

  const setPressed = (down: boolean): void => {
    if (!interactive) return;
    pressTargetRef.current = down ? 1 : 0;
    kickLoop();
  };

  const onMove = (e: PointerEvent<HTMLDivElement>): void => {
    if (!interactive || mode !== "webgl2" || reducedMotion) return;
    const r = rootRef.current?.getBoundingClientRect();
    if (!r || r.width === 0 || r.height === 0) return;
    const nx = ((e.clientX - r.left) / r.width) * 2 - 1;
    const ny = ((e.clientY - r.top) / r.height) * 2 - 1;
    lightRef.current = [DEFAULT_LIGHT_DIR[0] + nx * 0.15, DEFAULT_LIGHT_DIR[1] + ny * 0.1];
    paintRef.current();
  };

  return (
    <div
      ref={rootRef}
      className={className ? `crt-cast-surface ${className}` : "crt-cast-surface"}
      data-cast-state={state}
      data-cast-mode={mode}
      data-cast-scheme={effectiveScheme}
      onPointerDown={() => setPressed(true)}
      onPointerUp={() => setPressed(false)}
      onPointerLeave={() => {
        lightRef.current = DEFAULT_LIGHT_DIR;
        setPressed(false);
      }}
      onPointerMove={onMove}
    >
      <canvas ref={canvasRef} className="crt-cast-canvas" />
      <div className="crt-cast-content">{children}</div>
    </div>
  );
}
