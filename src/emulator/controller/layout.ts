import type { InputOwner } from "../model";

/** One key in GBA bit order. One unit is about 90 px in the pane, and y points up. */
export interface KeyShape {
  readonly name: string;
  readonly x: number;
  readonly y: number;
  readonly halfW: number;
  readonly halfH: number;
  readonly angle: number;
  readonly radius: number;
}

const LEAN = (10 * Math.PI) / 180;
export const SLANT = Math.tan(LEAN);

const key = (
  name: string,
  x: number,
  y: number,
  halfW: number,
  halfH: number,
  radius: number,
  angle = 0,
): KeyShape => ({ name, x, y, halfW, halfH, angle, radius });

export const GAME_KEYS: readonly KeyShape[] = [
  key("A", 0.845, -0.02, 0.14, 0.14, 0.07),
  key("B", 0.495, -0.15, 0.14, 0.14, 0.07),
  key("Select", -0.13, -0.085, 0.092, 0.058, 0.056),
  key("Start", 0.13, -0.085, 0.092, 0.058, 0.056),
  key("Right", -0.435, -0.085, 0.115, 0.115, 0.048),
  key("Left", -0.905, -0.085, 0.115, 0.115, 0.048),
  key("Up", -0.67, 0.15, 0.115, 0.115, 0.048),
  key("Down", -0.67, -0.32, 0.115, 0.115, 0.048),
  key("R", 0.735, 0.392, 0.25, 0.066, 0.045, -LEAN),
  key("L", -0.735, 0.392, 0.25, 0.066, 0.045, LEAN),
];
export const OWNER_KEY = GAME_KEYS.length;
export const KEYS: readonly KeyShape[] = [...GAME_KEYS, key("Owner", 0, 0.15, 0.118, 0.118, 0.116)];

/** The scene: the cartridge's dock on the left, joined to the controller on the right. */
export const SCENE = {
  aspect: 394 / 178,
  halfWidth: 2.18,
  controllerX: 0.8,
  dockX: -1.27,
  dockY: 0.13,
  tilt: 0.4,
  eye: 9,
  raise: 0.085,
} as const;

/** Each trace's corner under the controller, and the key it belongs to, from the top trace down. */
export const TRACES: readonly { readonly x: number; readonly key: number }[] = [
  { x: -0.97, key: 5 },
  { x: -0.8, key: 9 },
  { x: -0.72, key: 6 },
  { x: -0.64, key: 7 },
  { x: -0.4, key: 4 },
  { x: -0.13, key: 2 },
  { x: 0.13, key: 3 },
  { x: 0.46, key: 1 },
  { x: 0.655, key: 8 },
  { x: 0.9, key: 0 },
];

export interface ScenePoint {
  readonly x: number;
  readonly y: number;
}

const KEY_TOP = 0.24;

/** Where a pointer lands on the key tops, given its position in the picture from 0 to 1. */
export function toScene(u: number, v: number, flat: boolean): ScenePoint {
  const across = (u * 2 - 1) * SCENE.halfWidth;
  const up = ((1 - v * 2) / SCENE.aspect) * SCENE.halfWidth;
  if (flat) return { x: across, y: up + SCENE.raise };
  const sin = Math.sin(SCENE.tilt);
  const cos = Math.cos(SCENE.tilt);
  const { eye, raise } = SCENE;
  const eyeY = -eye * sin + raise * cos;
  const eyeZ = eye * cos + raise * sin;
  const t = (KEY_TOP - eyeZ) / (-cos * eye + sin * up);
  return { x: across * t, y: eyeY + (sin * eye + cos * up) * t };
}

export type HitTarget = { readonly kind: "key"; readonly key: number } | { readonly kind: "body" };

const TOUCH_SLACK = 0.03;

export function hitTest({ x, y }: ScenePoint): HitTarget | null {
  const px = x - SCENE.controllerX;
  const index = KEYS.findIndex(
    (k) => Math.abs(px - k.x) < k.halfW + TOUCH_SLACK && Math.abs(y - k.y) < k.halfH + TOUCH_SLACK,
  );
  if (index >= 0) return { kind: "key", key: index };
  return Math.abs(px) < 1.22 && Math.abs(y) < 0.64 ? { kind: "body" } : null;
}

/** Reads like a move, such as "Right + A". */
export function describeKeys(mask: number): string {
  return GAME_KEYS.filter((_, i) => (mask >> i) & 1)
    .map((k) => k.name)
    .reverse()
    .join(" + ");
}

export const otherOwner = (owner: InputOwner): InputOwner =>
  owner === "human" ? "agent" : "human";
