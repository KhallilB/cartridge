import { type OklchColor, type SchemePalette, oklchToLinearSrgb } from "../schemes";

export type CastMaterialState = "clear" | "filled" | "sealed" | "raised" | "stamped";
export type CastRenderMode = "webgl2" | "flat";
export type CastValueStatus = "suggested" | "approved" | "sealed";
export type RgbTuple = readonly [number, number, number];

export interface CastUniforms {
  readonly state: CastMaterialState;
  readonly fillProgress: number;
  readonly pressProgress: number;
  readonly lightDir: readonly [number, number];
  readonly filmRgb: RgbTuple;
  readonly bodyRgb: RgbTuple;
  readonly deepRgb: RgbTuple;
  readonly reducedMotion: boolean;
}

export interface CastMaterialDefinition {
  readonly id: string;
  readonly vert: string;
  readonly frag: string;
  readonly uniformNames: readonly string[];
}

// Decouples React surfaces from WebGL2 so kbui's shared compositor can swap in cleanly.
export interface CastRendererPort {
  mount(canvas: HTMLCanvasElement, onContextLost?: () => void): boolean;
  render(uniforms: CastUniforms): void;
  resize(width: number, height: number, dpr: number): void;
  dispose(): void;
}

export type CastRendererFactory = () => CastRendererPort;

const LIGHT_RAD = (10 * Math.PI) / 180;
export const DEFAULT_LIGHT_DIR: readonly [number, number] = [
  Number(Math.sin(LIGHT_RAD).toFixed(5)),
  Number((-Math.cos(LIGHT_RAD)).toFixed(5)),
];

export const STATE_FILL_TARGET: Readonly<Record<CastMaterialState, number>> = {
  clear: 0,
  filled: 1,
  sealed: 1,
  raised: 1,
  stamped: 1,
};

function clampLinear(c: OklchColor): RgbTuple {
  const [r, g, b] = oklchToLinearSrgb(c.l, c.c, c.h);
  return [Math.min(1, Math.max(0, r)), Math.min(1, Math.max(0, g)), Math.min(1, Math.max(0, b))];
}

export function resolveCastPaletteRgb(p: SchemePalette): {
  readonly film: RgbTuple;
  readonly body: RgbTuple;
  readonly deep: RgbTuple;
} {
  return { film: clampLinear(p.film), body: clampLinear(p.body), deep: clampLinear(p.deep) };
}
