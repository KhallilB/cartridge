import { type OklchColor, type SchemePalette, oklchToLinearSrgb } from "../schemes";

export type CastRenderMode = "webgl2" | "flat";
export type RgbTuple = readonly [number, number, number];

export interface CastMaterialDefinition {
  readonly id: string;
  readonly vert: string;
  readonly frag: string;
  readonly uniformNames: readonly string[];
}

export interface CartridgeRibSpec {
  readonly filmRgb: RgbTuple;
  readonly agent: boolean;
}

export interface CartridgeArtSpec {
  readonly source: TexImageSource;
  readonly on: number;
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}

export interface CartridgeShotUniforms {
  readonly width: number;
  readonly height: number;
  readonly dpr: number;
  readonly cx: number;
  readonly cy: number;
  readonly halfWidth: number;
  readonly radius: number;
  readonly darkTheme: boolean;
  readonly live: number;
  readonly press: number;
  readonly point: readonly [number, number];
  readonly floor?: number;
  readonly filmRgb: RgbTuple;
  readonly bodyRgb: RgbTuple;
  readonly deepRgb: RgbTuple;
  readonly metalRgb: RgbTuple;
  readonly ribs: readonly CartridgeRibSpec[];
  readonly ribShift: number;
  readonly art: CartridgeArtSpec | null;
}

export interface CartridgeRendererPort {
  mount(canvas: HTMLCanvasElement, onContextLost?: () => void): boolean;
  render(uniforms: CartridgeShotUniforms): void;
  resize(width: number, height: number, dpr: number): void;
  dispose(): void;
}

export type CartridgeRendererFactory = () => CartridgeRendererPort;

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
