import { type SharedWebGL2Compositor, createWebGL2Compositor } from "./compositor";
import castFrag from "./shaders/cast.frag?raw";
import castVert from "./shaders/cast.vert?raw";
import type {
  CastMaterialDefinition,
  CastMaterialState,
  CastRendererPort,
  CastUniforms,
} from "./types";

const CAST_MATERIAL_ID = "cast";

const STATE_INDEX: Readonly<Record<CastMaterialState, number>> = {
  clear: 0,
  filled: 1,
  sealed: 2,
  raised: 3,
  stamped: 4,
};

export const CAST_MATERIAL: CastMaterialDefinition = {
  id: CAST_MATERIAL_ID,
  vert: castVert,
  frag: castFrag,
  uniformNames: ["u_state", "u_fill", "u_press", "u_light", "u_film", "u_body", "u_deep"],
};

export function createSharedCompositor(
  createCanvas?: () => HTMLCanvasElement,
): SharedWebGL2Compositor {
  const compositor = createWebGL2Compositor(createCanvas);
  compositor.registerMaterial(CAST_MATERIAL);
  return compositor;
}

const defaultCompositor = createSharedCompositor();

export function getDefaultCompositor(): SharedWebGL2Compositor {
  return defaultCompositor;
}

export function registerMaterial(def: CastMaterialDefinition): void {
  defaultCompositor.registerMaterial(def);
}

export function createCastRendererOn(compositor: SharedWebGL2Compositor): CastRendererPort {
  let targetCanvas: HTMLCanvasElement | null = null;
  let targetCtx: CanvasRenderingContext2D | null = null;
  let mounted = false;
  let lostCb: (() => void) | undefined;

  return {
    mount(canvas, onContextLost) {
      if (mounted) this.dispose();
      const ctx2d = canvas.getContext("2d");
      if (!ctx2d || !compositor.acquire(CAST_MATERIAL_ID, onContextLost)) return false;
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
    render(u: CastUniforms) {
      if (!targetCanvas || !targetCtx || !mounted) return;
      compositor.draw(CAST_MATERIAL_ID, targetCanvas, targetCtx, (gl, locs) => {
        gl.uniform1i(locs.u_state ?? null, STATE_INDEX[u.state]);
        gl.uniform1f(locs.u_fill ?? null, u.fillProgress);
        gl.uniform1f(locs.u_press ?? null, u.pressProgress);
        gl.uniform2f(locs.u_light ?? null, u.lightDir[0], u.lightDir[1]);
        gl.uniform3f(locs.u_film ?? null, u.filmRgb[0], u.filmRgb[1], u.filmRgb[2]);
        gl.uniform3f(locs.u_body ?? null, u.bodyRgb[0], u.bodyRgb[1], u.bodyRgb[2]);
        gl.uniform3f(locs.u_deep ?? null, u.deepRgb[0], u.deepRgb[1], u.deepRgb[2]);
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

export function createWebGL2CastRenderer(): CastRendererPort {
  return createCastRendererOn(defaultCompositor);
}
