import { type SharedWebGL2Compositor, createWebGL2Compositor } from "./compositor";
import castFrag from "./shaders/cast.frag?raw";
import castVert from "./shaders/cast.vert?raw";
import type {
  CartridgeRendererPort,
  CartridgeShotUniforms,
  CastMaterialDefinition,
  RgbTuple,
} from "./types";

const CAST_MATERIAL_ID = "cast";
const MAX_BOXES = 4;
const MAX_LAYERS = 10;
const IDENTITY_MAT2 = new Float32Array([1, 0, 0, 1]);
const DOWN_10_DEG: readonly [number, number] = [0.1676, 0.9859];

const SCALAR_UNIFORMS =
  "u_size u_point u_light u_press u_sheen u_matte u_dark u_time u_k u_dens u_wedge u_shape u_art u_layers u_level u_inv u_mid u_cen u_dn u_depth u_ribs u_live u_board u_metal u_see u_lift u_shade u_px u_strata u_fade u_tex u_texbox u_set[0] u_set[1] u_set[2]".split(
    " ",
  );

const CAST_UNIFORM_NAMES: readonly string[] = [
  ...SCALAR_UNIFORMS,
  ...Array.from({ length: MAX_BOXES }, (_, i) => [
    `u_box[${i}]`,
    `u_prop[${i}]`,
    `u_film[${i}]`,
    `u_body[${i}]`,
    `u_deep[${i}]`,
  ]).flat(),
  ...Array.from({ length: MAX_LAYERS }, (_, i) => `u_lay[${i}]`),
];

export const CAST_MATERIAL: CastMaterialDefinition = {
  id: CAST_MATERIAL_ID,
  vert: castVert,
  frag: castFrag,
  uniformNames: CAST_UNIFORM_NAMES,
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

function setBaseJcUniforms(
  gl: WebGL2RenderingContext,
  locs: Readonly<Record<string, WebGLUniformLocation | null>>,
  width: number,
  height: number,
  darkTheme: boolean,
): void {
  const f1 = (name: string, v: number) => gl.uniform1f(locs[name] ?? null, v);
  gl.uniformMatrix2fv(locs.u_inv ?? null, false, IDENTITY_MAT2);
  gl.uniform2f(locs.u_mid ?? null, 0, 0);
  gl.uniform2f(locs.u_cen ?? null, 0, 0);
  gl.uniform2f(locs.u_dn ?? null, DOWN_10_DEG[0], DOWN_10_DEG[1]);
  gl.uniform3f(locs.u_depth ?? null, 0, 0, 0);
  gl.uniform2f(locs.u_size ?? null, width, height);
  for (const z of [
    "u_see",
    "u_lift",
    "u_board",
    "u_shade",
    "u_strata",
    "u_time",
    "u_wedge",
    "u_sheen",
    "u_layers",
    "u_level",
  ]) {
    f1(z, 0);
  }
  f1("u_fade", 1);
  f1("u_px", 1);
  f1("u_k", 1);
  f1("u_dark", darkTheme ? 1 : 0);
  for (let i = 1; i < MAX_BOXES; i += 1) {
    gl.uniform4f(locs[`u_box[${i}]`] ?? null, 0, 0, 0, 0);
    gl.uniform4f(locs[`u_prop[${i}]`] ?? null, 0, 0, 0, 0);
  }
}

function bindBox0(
  gl: WebGL2RenderingContext,
  locs: Readonly<Record<string, WebGLUniformLocation | null>>,
  box: readonly [number, number, number, number],
  prop: readonly [number, number, number, number],
  setRgb: readonly [RgbTuple, RgbTuple, RgbTuple],
  boxRgb: readonly [RgbTuple, RgbTuple, RgbTuple],
): void {
  gl.uniform3fv(locs["u_set[0]"] ?? null, setRgb[0]);
  gl.uniform3fv(locs["u_set[1]"] ?? null, setRgb[1]);
  gl.uniform3fv(locs["u_set[2]"] ?? null, setRgb[2]);
  gl.uniform4f(locs["u_box[0]"] ?? null, box[0], box[1], box[2], box[3]);
  gl.uniform4f(locs["u_prop[0]"] ?? null, prop[0], prop[1], prop[2], prop[3]);
  gl.uniform3fv(locs["u_film[0]"] ?? null, boxRgb[0]);
  gl.uniform3fv(locs["u_body[0]"] ?? null, boxRgb[1]);
  gl.uniform3fv(locs["u_deep[0]"] ?? null, boxRgb[2]);
}

function createMountedPort(
  compositor: SharedWebGL2Compositor,
  onRender: (
    canvas: HTMLCanvasElement,
    ctx2d: CanvasRenderingContext2D,
    uniforms: CartridgeShotUniforms,
  ) => void,
): CartridgeRendererPort {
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
      const w = Math.max(1, Math.round(Math.max(1, width) * dpr));
      const h = Math.max(1, Math.round(Math.max(1, height) * dpr));
      if (targetCanvas.width !== w) targetCanvas.width = w;
      if (targetCanvas.height !== h) targetCanvas.height = h;
    },
    render(u) {
      if (!targetCanvas || !targetCtx || !mounted) return;
      onRender(targetCanvas, targetCtx, u);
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

export function createCartridgeRendererOn(
  compositor: SharedWebGL2Compositor,
): CartridgeRendererPort {
  return createMountedPort(compositor, (canvas, ctx2d, u) => {
    const scale = u.halfWidth / 96;
    const clipBottomPx =
      u.floor === undefined ? 0 : Math.max(0, Math.round((u.height - u.floor) * u.dpr));
    const rgb: readonly [RgbTuple, RgbTuple, RgbTuple] = [u.filmRgb, u.bodyRgb, u.deepRgb];
    compositor.draw(
      CAST_MATERIAL_ID,
      canvas,
      ctx2d,
      (gl, locs) => {
        setBaseJcUniforms(gl, locs, u.width, u.height, u.darkTheme);
        gl.uniform2f(locs.u_point ?? null, u.point[0], u.point[1]);
        gl.uniform3f(locs.u_light ?? null, u.point[0], u.point[1], 0.35);
        gl.uniform1f(locs.u_press ?? null, u.press);
        gl.uniform1f(locs.u_matte ?? null, 0);
        gl.uniform1f(locs.u_dens ?? null, 1.05);
        gl.uniform1f(locs.u_shape ?? null, 1);
        gl.uniform2f(locs.u_ribs ?? null, u.ribs.length, u.ribShift);
        gl.uniform1f(locs.u_live ?? null, u.live);
        gl.uniform3f(locs.u_metal ?? null, u.metalRgb[0], u.metalRgb[1], u.metalRgb[2]);
        bindBox0(
          gl,
          locs,
          [u.cx, u.cy, u.halfWidth, 62 * scale],
          [u.radius * scale, 0, 0, 0],
          rgb,
          rgb,
        );
        for (let i = 0; i < Math.min(8, u.ribs.length); i += 1) {
          const rib = u.ribs[i];
          if (rib)
            gl.uniform4f(
              locs[`u_lay[${i}]`] ?? null,
              rib.filmRgb[0],
              rib.filmRgb[1],
              rib.filmRgb[2],
              rib.agent ? -1 : 1,
            );
        }
        if (u.art) {
          gl.uniform1i(locs.u_tex ?? null, 0);
          gl.uniform1f(locs.u_art ?? null, Math.max(0.001, u.art.on));
          gl.uniform4f(locs.u_texbox ?? null, u.art.x, u.art.y, u.art.w, u.art.h);
        } else {
          gl.uniform1f(locs.u_art ?? null, 0);
        }
      },
      { clipBottomPx, textureSource: u.art?.source ?? null },
    );
  });
}

export function createWebGL2CartridgeRenderer(): CartridgeRendererPort {
  return createCartridgeRendererOn(defaultCompositor);
}
