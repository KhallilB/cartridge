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
  const hoverRef = useRef<SpringState>({ value: 0, velocity: 0, settled: true });
  const hoverTargetRef = useRef(0);
  const hoverXRef = useRef<SpringState>({ value: 0.5, velocity: 0, settled: true });
  const hoverXTargetRef = useRef(0.5);
  const hoverYRef = useRef<SpringState>({ value: 0.5, velocity: 0, settled: true });
  const hoverYTargetRef = useRef(0.5);
  const lightRef = useRef<readonly [number, number]>(DEFAULT_LIGHT_DIR);
  const [mode, setMode] = useState<CastRenderMode>("flat");
  const [reducedMotion, setReducedMotion] = useState(getReducedMotion);
  const [inheritedScheme, setInheritedScheme] = useState<SchemeId>(DEFAULT_SCHEME_ID);
  const effectiveScheme = scheme ?? inheritedScheme;
  const paletteRgb = useMemo(
    () => resolveCastPaletteRgb(computeSchemePalette(effectiveScheme)),
    [effectiveScheme],
  );

  const paint = useCallback(() => {
    const renderState: CastMaterialState =
      state === "clear" && fillRef.current.value > 0 ? "filled" : state;
    const engage = reducedMotion ? 0 : hoverRef.current.value * (1 - pressRef.current.value);
    const hx = hoverXRef.current.value;
    const hy = hoverYRef.current.value;
    const root = rootRef.current;
    if (root) {
      const rx = (0.5 - hy) * engage * 4.5;
      const ry = (hx - 0.5) * engage * 5.5;
      root.style.transform =
        Math.abs(rx) > 0.02 || Math.abs(ry) > 0.02
          ? `perspective(480px) rotateX(${rx.toFixed(2)}deg) rotateY(${ry.toFixed(2)}deg)`
          : "";
    }
    rendererRef.current?.render({
      state: renderState,
      fillProgress: fillRef.current.value,
      pressProgress: pressRef.current.value,
      lightDir: lightRef.current,
      hoverLight: [hx, hy, engage],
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
    const ft = fillTargetRef.current;
    const pt = pressTargetRef.current;
    const ht = hoverTargetRef.current;
    const xt = hoverXTargetRef.current;
    const yt = hoverYTargetRef.current;
    if (reducedMotion) {
      fillRef.current = stepSpring(fillRef.current, ft, SPRINGS.settle, 0, true);
      pressRef.current = stepSpring(pressRef.current, pt, SPRINGS.press, 0, true);
      hoverRef.current = stepSpring(hoverRef.current, 0, SPRINGS.arrive, 0, true);
      hoverXRef.current = stepSpring(hoverXRef.current, 0.5, SPRINGS.arrive, 0, true);
      hoverYRef.current = stepSpring(hoverYRef.current, 0.5, SPRINGS.arrive, 0, true);
      paint();
      return;
    }
    const needsStep =
      fillRef.current.value !== ft ||
      !fillRef.current.settled ||
      pressRef.current.value !== pt ||
      !pressRef.current.settled ||
      hoverRef.current.value !== ht ||
      !hoverRef.current.settled ||
      hoverXRef.current.value !== xt ||
      !hoverXRef.current.settled ||
      hoverYRef.current.value !== yt ||
      !hoverYRef.current.settled;
    if (!needsStep) {
      paint();
      return;
    }
    if (rafRef.current !== null) return;
    lastTsRef.current = null;
    const tick = (ts: number): void => {
      rafRef.current = null;
      const dt =
        lastTsRef.current === null ? 1 / 60 : Math.min(0.05, (ts - lastTsRef.current) / 1000);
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
      hoverRef.current = stepSpring(
        hoverRef.current,
        hoverTargetRef.current,
        SPRINGS.arrive,
        dt,
        false,
      );
      hoverXRef.current = stepSpring(
        hoverXRef.current,
        hoverXTargetRef.current,
        SPRINGS.arrive,
        dt,
        false,
      );
      hoverYRef.current = stepSpring(
        hoverYRef.current,
        hoverYTargetRef.current,
        SPRINGS.arrive,
        dt,
        false,
      );
      paintRef.current();
      if (
        !fillRef.current.settled ||
        !pressRef.current.settled ||
        !hoverRef.current.settled ||
        !hoverXRef.current.settled ||
        !hoverYRef.current.settled
      ) {
        rafRef.current = window.requestAnimationFrame(tick);
      }
    };
    rafRef.current = window.requestAnimationFrame(tick);
  }, [mode, paint, reducedMotion]);
  useEffect(() => {
    const mq =
      typeof window !== "undefined"
        ? window.matchMedia?.("(prefers-reduced-motion: reduce)")
        : null;
    if (!mq) return;
    const onChange = (e: MediaQueryListEvent): void => setReducedMotion(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);
  useEffect(() => {
    const canvas = canvasRef.current;
    const root = rootRef.current;
    if (!canvas) return;
    const stopRaf = (): void => {
      if (rafRef.current !== null) window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    };
    const port = factoryRef.current();
    if (
      !port.mount(canvas, () => {
        stopRaf();
        setMode("flat");
      })
    ) {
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
      stopRaf();
      port.dispose();
      rendererRef.current = null;
    };
  }, []);
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    for (const [k, v] of Object.entries(schemeToCssVars(effectiveScheme))) {
      root.style.setProperty(k, v);
    }
    if (scheme !== undefined) return;
    const host = root.closest("[data-scheme]");
    const sync = (): void => setInheritedScheme(parseSchemeId(host?.getAttribute("data-scheme")));
    sync();
    if (!host || typeof MutationObserver === "undefined") return;
    const obs = new MutationObserver(sync);
    obs.observe(host, { attributes: true, attributeFilter: ["data-scheme"] });
    return () => obs.disconnect();
  }, [effectiveScheme, scheme]);
  useEffect(() => kickLoop(), [kickLoop]);
  const setPressed = (down: boolean): void => {
    if (!interactive) return;
    pressTargetRef.current = down ? 1 : 0;
    kickLoop();
  };
  const onMove = (e: PointerEvent<HTMLDivElement>): void => {
    if (mode !== "webgl2" || reducedMotion) return;
    const r = rootRef.current?.getBoundingClientRect();
    if (!r || !r.width || !r.height) return;
    const nx = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    const ny = Math.min(1, Math.max(0, (e.clientY - r.top) / r.height));
    hoverTargetRef.current = 1;
    hoverXTargetRef.current = nx;
    hoverYTargetRef.current = ny;
    lightRef.current = [
      DEFAULT_LIGHT_DIR[0] + (nx * 2 - 1) * 0.15,
      DEFAULT_LIGHT_DIR[1] + (ny * 2 - 1) * 0.1,
    ];
    kickLoop();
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
        hoverTargetRef.current = 0;
        hoverXTargetRef.current = 0.5;
        hoverYTargetRef.current = 0.5;
        pressTargetRef.current = 0;
        kickLoop();
      }}
      onPointerMove={onMove}
    >
      <canvas ref={canvasRef} className="crt-cast-canvas" />
      <div className="crt-cast-content">{children}</div>
    </div>
  );
}
