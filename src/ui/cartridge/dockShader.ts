import { getDefaultCompositor } from "../cast/castShader";
import type { SharedWebGL2Compositor } from "../cast/compositor";
import castVert from "../cast/shaders/cast.vert?raw";
import type { CastMaterialDefinition, RgbTuple } from "../cast/types";
import {
  type MetalKind,
  type OklchColor,
  SCHEMES,
  type SchemePalette,
  oklchToLinearSrgb,
} from "../schemes";
import dockFrag from "./shaders/dock.frag?raw";

const DOCK_MATERIAL_ID = "dock";

export const CANONICAL_METAL_RGB: Readonly<Record<MetalKind, RgbTuple>> = {
  copper: [0.78, 0.36, 0.19],
  gold: [0.86, 0.58, 0.22],
  silver: [0.6, 0.68, 0.78],
};

export interface DockUniforms {
  readonly width: number;
  readonly height: number;
  readonly scale: number;
  readonly dpr: number;
  readonly front: boolean;
  readonly seat: number;
  readonly dip: number;
  readonly darkTheme: boolean;
  readonly filmRgb: RgbTuple;
  readonly bodyRgb: RgbTuple;
  readonly metalRgb: RgbTuple;
}

export interface DockRendererPort {
  mount(canvas: HTMLCanvasElement, onContextLost?: () => void): boolean;
  render(uniforms: DockUniforms): void;
  resize(width: number, height: number, dpr: number): void;
  dispose(): void;
}

export type DockRendererFactory = () => DockRendererPort;

export const DOCK_MATERIAL: CastMaterialDefinition = {
  id: DOCK_MATERIAL_ID,
  vert: castVert,
  frag: dockFrag,
  uniformNames: [
    "u_size",
    "u_k",
    "u_px",
    "u_dark",
    "u_front",
    "u_on",
    "u_near",
    "u_seat",
    "u_dip",
    "u_film",
    "u_body",
    "u_metal",
  ],
};

function clamp01(v: number): number {
  return Math.min(1, Math.max(0, v));
}

function clampLinear(c: OklchColor): RgbTuple {
  const [r, g, b] = oklchToLinearSrgb(c.l, c.c, c.h);
  return [clamp01(r), clamp01(g), clamp01(b)];
}

// Front-rail landing dip: peaks mid-seating (seat 1->2) and adds tactile press depth.
export function computeDockDip(seat: number, press = 0): number {
  const e = clamp01(seat - 1);
  return 4 * e * (1 - e) * 1.6 + press * 0.8;
}

export function resolveDockPaletteRgb(p: SchemePalette): {
  readonly film: RgbTuple;
  readonly body: RgbTuple;
  readonly metal: RgbTuple;
} {
  return {
    film: clampLinear(p.film),
    body: clampLinear(p.body),
    metal: CANONICAL_METAL_RGB[SCHEMES[p.id].metal],
  };
}

export function createDockRendererOn(compositor: SharedWebGL2Compositor): DockRendererPort {
  if (!compositor.hasMaterial(DOCK_MATERIAL_ID)) {
    compositor.registerMaterial(DOCK_MATERIAL);
  }
  let targetCanvas: HTMLCanvasElement | null = null;
  let targetCtx: CanvasRenderingContext2D | null = null;
  let mounted = false;
  let lostCb: (() => void) | undefined;

  return {
    mount(canvas, onContextLost) {
      if (mounted) this.dispose();
      const ctx2d = canvas.getContext("2d");
      if (!ctx2d || !compositor.acquire(DOCK_MATERIAL_ID, onContextLost)) return false;
      targetCanvas = canvas;
      targetCtx = ctx2d;
      lostCb = onContextLost;
      mounted = true;
      return true;
    },
    resize(width, height, dpr) {
      if (!targetCanvas || !mounted) return;
      const w = Math.max(1, Math.round(width * dpr));
      const h = Math.max(1, Math.round(height * dpr));
      if (targetCanvas.width !== w) targetCanvas.width = w;
      if (targetCanvas.height !== h) targetCanvas.height = h;
    },
    render(u: DockUniforms) {
      if (!targetCanvas || !targetCtx || !mounted) return;
      const k = Math.max(0.01, u.scale);
      const dpr = Math.max(1, u.dpr);
      compositor.draw(DOCK_MATERIAL_ID, targetCanvas, targetCtx, (gl, locs) => {
        gl.uniform2f(locs.u_size ?? null, u.width, u.height);
        gl.uniform1f(locs.u_k ?? null, k);
        gl.uniform1f(locs.u_px ?? null, 1 / (k * dpr));
        gl.uniform1f(locs.u_dark ?? null, u.darkTheme ? 1 : 0);
        gl.uniform1f(locs.u_front ?? null, u.front ? 1 : 0);
        gl.uniform1f(locs.u_on ?? null, clamp01(u.seat - 1));
        gl.uniform1f(locs.u_near ?? null, clamp01(u.seat * 0.6));
        gl.uniform1f(locs.u_seat ?? null, u.seat);
        gl.uniform1f(locs.u_dip ?? null, u.dip);
        gl.uniform3f(locs.u_film ?? null, u.filmRgb[0], u.filmRgb[1], u.filmRgb[2]);
        gl.uniform3f(locs.u_body ?? null, u.bodyRgb[0], u.bodyRgb[1], u.bodyRgb[2]);
        gl.uniform3f(locs.u_metal ?? null, u.metalRgb[0], u.metalRgb[1], u.metalRgb[2]);
      });
    },
    dispose() {
      if (!mounted) return;
      compositor.release(lostCb);
      targetCanvas = targetCtx = null;
      lostCb = undefined;
      mounted = false;
    },
  };
}

export function createWebGL2DockRenderer(): DockRendererPort {
  return createDockRendererOn(getDefaultCompositor());
}
