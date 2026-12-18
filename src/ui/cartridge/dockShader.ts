import { getDefaultCompositor } from "../cast/castShader";
import type { SharedWebGL2Compositor } from "../cast/compositor";
import castVert from "../cast/shaders/cast.vert?raw";
import type { CastMaterialDefinition, RgbTuple } from "../cast/types";
import { type OklchColor, type SchemePalette, oklchToLinearSrgb } from "../schemes";
import dockFrag from "./shaders/dock.frag?raw";

const DOCK_MATERIAL_ID = "dock";

export interface DockUniforms {
  readonly seatProgress: number;
  readonly dipProgress: number;
  readonly detailVisibility: number;
  readonly darkTheme: boolean;
  readonly lightDir: readonly [number, number];
  readonly leadRgb: RgbTuple;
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
  uniformNames: ["u_seat", "u_dip", "u_detail", "u_dark", "u_light", "u_lead", "u_metal"],
};

function clampLinear(c: OklchColor): RgbTuple {
  const [r, g, b] = oklchToLinearSrgb(c.l, c.c, c.h);
  return [Math.min(1, Math.max(0, r)), Math.min(1, Math.max(0, g)), Math.min(1, Math.max(0, b))];
}

export function resolveDockPaletteRgb(p: SchemePalette): {
  readonly lead: RgbTuple;
  readonly metal: RgbTuple;
} {
  return { lead: clampLinear(p.body), metal: clampLinear(p.metal) };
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
      compositor.draw(DOCK_MATERIAL_ID, targetCanvas, targetCtx, (gl, locs) => {
        gl.uniform1f(locs.u_seat ?? null, u.seatProgress);
        gl.uniform1f(locs.u_dip ?? null, u.dipProgress);
        gl.uniform1f(locs.u_detail ?? null, u.detailVisibility);
        gl.uniform1f(locs.u_dark ?? null, u.darkTheme ? 1 : 0);
        gl.uniform2f(locs.u_light ?? null, u.lightDir[0], u.lightDir[1]);
        gl.uniform3f(locs.u_lead ?? null, u.leadRgb[0], u.leadRgb[1], u.leadRgb[2]);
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
