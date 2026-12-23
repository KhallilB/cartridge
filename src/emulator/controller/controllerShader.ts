import { CANONICAL_METAL_RGB } from "../../ui/cartridge";
import { getDefaultCompositor } from "../../ui/cast/castShader";
import type { SharedWebGL2Compositor } from "../../ui/cast/compositor";
import castVert from "../../ui/cast/shaders/cast.vert?raw";
import { type CastMaterialDefinition, resolveCastPaletteRgb } from "../../ui/cast/types";
import { SCHEMES, type SchemeId, computeSchemePalette } from "../../ui/schemes";
import { createGlyphAtlas } from "./glyphs";
import { KEYS, SCENE, TRACES } from "./layout";
import { type ControllerPose, LIGHT_SPEED, PULSES_PER_KEY, type Pulse, lineShows } from "./motion";
import controllerFrag from "./shaders/controller.frag?raw";

export const CONTROLLER_MATERIAL: CastMaterialDefinition = {
  id: "controller",
  vert: castVert,
  frag: controllerFrag,
  uniformNames: [
    "u_size",
    "u_jitter",
    "u_half",
    "u_still",
    "u_speed",
    "u_film",
    "u_body",
    "u_deep",
    "u_metal",
    "u_turn",
    "u_place",
    "u_key",
    "u_keyLook",
    "u_dye",
    "u_edge",
    "u_trace",
    "u_pulse",
    "u_sheet",
    "u_sheetFade",
    "u_glyph",
  ],
};

const KEY_TRAVEL = 0.052;
const NO_PULSE = [-1, 0, 0, 0];

const KEY_BOXES = new Float32Array(KEYS.flatMap((k) => [k.x, k.y, k.halfW, k.halfH]));
const TRACE_ENDS = new Float32Array(TRACES.flatMap((t) => [t.x, t.key]));

/** Table to controller, column by column. */
function turnMatrix({ yaw, pitch }: ControllerPose): Float32Array {
  const cy = Math.cos(yaw);
  const sy = Math.sin(yaw);
  const cx = Math.cos(pitch);
  const sx = Math.sin(pitch);
  return new Float32Array([cy, sx * sy, -cx * sy, 0, cx, sx, sy, -sx * cy, cx * cy]);
}

function pulseData({ pulses, time }: ControllerPose): Float32Array {
  const one = (p: Pulse | undefined) =>
    p ? [time - p.at, p.on ? 1 : 0, p.from, p.owner === "agent" ? 1 : 0] : NO_PULSE;
  return new Float32Array(
    pulses.flatMap((row) => Array.from({ length: PULSES_PER_KEY }, (_, n) => one(row[n])).flat()),
  );
}

/** Evenly spread offsets inside a pixel, so repeated frames smooth the edges. */
function halton(index: number, base: number): number {
  let result = 0;
  let fraction = 1;
  for (let i = index; i > 0; i = Math.floor(i / base)) {
    fraction /= base;
    result += fraction * (i % base);
  }
  return result;
}

export interface ControllerFrame {
  readonly pose: ControllerPose;
  readonly scheme: SchemeId;
  readonly reduced: boolean;
  /** How much of this frame replaces the last one, from 0 to 1. */
  readonly blend: number;
}

export interface ControllerRenderer {
  draw(frame: ControllerFrame): void;
  /** Draws the letters again, once the app's typeface has loaded. */
  refreshGlyphs(): void;
  dispose(): void;
}

/** Null when WebGL2 is unavailable, so the caller can draw the flat version. */
export function createControllerRenderer(
  canvas: HTMLCanvasElement,
  onContextLost: () => void,
  compositor: SharedWebGL2Compositor = getDefaultCompositor(),
): ControllerRenderer | null {
  const target = canvas.getContext("2d");
  if (!target) return null;
  if (!compositor.hasMaterial(CONTROLLER_MATERIAL.id)) {
    compositor.registerMaterial(CONTROLLER_MATERIAL);
  }
  if (!compositor.acquire(CONTROLLER_MATERIAL.id, onContextLost)) return null;
  let glyphs = createGlyphAtlas(KEYS);
  let frameNumber = 0;

  return {
    refreshGlyphs() {
      glyphs = createGlyphAtlas(KEYS);
    },
    draw({ pose, scheme, reduced, blend }) {
      frameNumber = (frameNumber % 32) + 1;
      const colours = resolveCastPaletteRgb(computeSchemePalette(scheme));
      const looks = KEYS.flatMap((k, i) => [
        (pose.sink[i] ?? 0) * KEY_TRAVEL,
        pose.glow[i] ?? 0,
        k.angle,
        k.radius,
      ]);
      compositor.draw(
        CONTROLLER_MATERIAL.id,
        canvas,
        target,
        (gl, at) => {
          const loc = (name: string) => at[name] ?? null;
          gl.uniform2f(loc("u_size"), canvas.width, canvas.height);
          gl.uniform2f(loc("u_jitter"), halton(frameNumber, 2) - 0.5, halton(frameNumber, 3) - 0.5);
          gl.uniform1f(loc("u_half"), SCENE.halfWidth);
          gl.uniform1f(loc("u_still"), reduced ? 1 : 0);
          gl.uniform1f(loc("u_speed"), LIGHT_SPEED);
          gl.uniform3fv(loc("u_film"), colours.film);
          gl.uniform3fv(loc("u_body"), colours.body);
          gl.uniform3fv(loc("u_deep"), colours.deep);
          gl.uniform3fv(loc("u_metal"), CANONICAL_METAL_RGB[SCHEMES[scheme].metal]);
          gl.uniformMatrix3fv(loc("u_turn"), false, turnMatrix(pose));
          gl.uniform3f(loc("u_place"), SCENE.controllerX, 0, pose.lift);
          gl.uniform4fv(loc("u_key"), KEY_BOXES);
          gl.uniform4fv(loc("u_keyLook"), looks);
          gl.uniform2f(loc("u_dye"), pose.from, pose.to);
          gl.uniform2f(loc("u_edge"), lineShows(pose.from) ? 1 : 0, lineShows(pose.to) ? 1 : 0);
          gl.uniform2fv(loc("u_trace"), TRACE_ENDS);
          gl.uniform4fv(loc("u_pulse"), pulseData(pose));
          gl.uniform3fv(
            loc("u_sheet"),
            pose.sheets.flatMap((s) => [s.out, s.x, s.fill]),
          );
          gl.uniform1f(loc("u_sheetFade"), pose.sheetFade);
          gl.uniform1i(loc("u_glyph"), 0);
        },
        { blend, ...(glyphs ? { staticTexture: glyphs } : {}) },
      );
    },
    dispose() {
      compositor.release(onContextLost);
    },
  };
}
