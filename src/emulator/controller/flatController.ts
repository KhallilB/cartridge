import { GLYPH_UNIT, drawGlyph } from "./glyphs";
import { KEYS, OWNER_KEY, SCENE, SLANT, TRACES } from "./layout";
import type { ControllerPose } from "./motion";

export interface FlatInk {
  readonly body: string;
  readonly film: string;
  readonly light: string;
  readonly line: string;
  readonly shell: string;
  readonly dark: string;
}

const STONE_INK = {
  light: "#eef1f6",
  line: "#8a94a6",
  shell: "#1b1f26",
  dark: "#0d1016",
} as const;

export const schemeInk = (body: string, film: string): FlatInk => ({ ...STONE_INK, body, film });

export const FORCED_INK: FlatInk = {
  body: "Canvas",
  film: "Highlight",
  light: "CanvasText",
  line: "CanvasText",
  shell: "Canvas",
  dark: "Canvas",
};

const SHELL: readonly (readonly [number, number])[] = [
  [-0.52, 0.62],
  [0.52, 0.62],
  [1.2, 0.5],
  [1.2, -0.62],
  [-1.2, -0.62],
  [-1.2, 0.5],
];

/** The same shapes and states without WebGL. Ownership also shows as filled or outlined keys. */
export function drawFlatController(
  canvas: HTMLCanvasElement,
  pose: ControllerPose,
  ink: FlatInk,
): void {
  const g = canvas.getContext("2d");
  if (!g) return;
  const unit = canvas.width / (SCENE.halfWidth * 2);
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.clearRect(0, 0, canvas.width, canvas.height);
  g.setTransform(unit, 0, 0, -unit, canvas.width / 2, canvas.height / 2 + SCENE.raise * unit);
  g.lineJoin = "round";
  const lit = (key: number) => (pose.glow[key] ?? 0) > 0.5;
  const mine = pose.to > 0;

  TRACES.forEach((trace, j) => {
    const on = lit(trace.key);
    const y = -0.665 - 0.018 * j;
    const x = trace.x + SCENE.controllerX;
    const dock = SCENE.dockX + (4.5 - j) * 0.072;
    g.beginPath();
    g.moveTo(x, -0.5);
    g.lineTo(x, y);
    g.lineTo(dock, y);
    g.lineTo(dock, -0.2);
    g.lineWidth = on ? 0.018 : 0.007;
    g.strokeStyle = on ? (mine ? ink.film : ink.light) : ink.line;
    g.globalAlpha = on ? 1 : 0.4;
    g.stroke();
  });
  g.globalAlpha = pose.sheetFade;
  for (const { out, x, fill } of pose.sheets) {
    if (out < 0.01) continue;
    const filled = fill > 0.5;
    g.beginPath();
    g.roundRect(SCENE.dockX + x - 0.36, SCENE.dockY + out - 0.08, 0.72, 0.42, 0.045);
    g.fillStyle = filled ? ink.body : ink.shell;
    g.fill();
    g.setLineDash(filled ? [] : [0.05, 0.035]);
    g.lineWidth = 0.018;
    g.strokeStyle = filled ? ink.film : ink.light;
    g.stroke();
  }
  g.setLineDash([]);
  g.globalAlpha = 1;

  g.save();
  g.translate(SCENE.controllerX, 0);
  g.beginPath();
  g.moveTo(0, 0.62);
  for (let i = 1; i <= SHELL.length; i++) {
    const [ax, ay] = SHELL[i % SHELL.length] ?? [0, 0];
    const [bx, by] = SHELL[(i + 1) % SHELL.length] ?? [0, 0];
    g.arcTo(ax, ay, bx, by, 0.12);
  }
  g.closePath();
  g.fillStyle = ink.shell;
  g.fill();
  g.lineWidth = 0.02;
  g.strokeStyle = ink.line;
  g.stroke();

  KEYS.forEach((key, i) => {
    const along = key.x + key.y * SLANT;
    const yours = along > pose.from && along < pose.to;
    const on = lit(i);
    g.save();
    g.translate(key.x, key.y - (on ? 0.02 : 0));
    g.rotate(key.angle);
    g.beginPath();
    g.roundRect(-key.halfW, -key.halfH, key.halfW * 2, key.halfH * 2, key.radius);
    g.fillStyle = on ? (yours ? ink.film : ink.light) : yours ? ink.body : ink.shell;
    g.fill();
    g.lineWidth = 0.018;
    g.strokeStyle = yours ? ink.film : ink.line;
    g.stroke();
    g.scale(1 / GLYPH_UNIT, -1 / GLYPH_UNIT);
    const name = i === OWNER_KEY ? (yours ? "human" : "agent") : key.name;
    drawGlyph(g, name, on ? ink.dark : ink.light);
    g.restore();
  });
  g.restore();
}
