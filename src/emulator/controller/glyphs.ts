import { GAME_KEYS, type KeyShape, OWNER_KEY } from "./layout";

type Ink = CanvasRenderingContext2D;

/** Glyphs are drawn at this many pixels per scene unit, then scaled. */
export const GLYPH_UNIT = 600;
const ATLAS = { width: 1380, height: 720 } as const;
const ATLAS_SCALE = 0.5;

const FONT = '"Recursive Variable", Recursive, system-ui';
const LETTER_PX = { large: 112, small: 72 } as const;
export const GLYPH_FONT = `800 ${LETTER_PX.large}px ${FONT}`;

function drawMinus(g: Ink): void {
  g.beginPath();
  g.roundRect(-26, -6.5, 52, 13, 4);
  g.fill();
}

function drawPlus(g: Ink): void {
  g.beginPath();
  g.roundRect(-26, -6.5, 52, 13, 4);
  g.roundRect(-6.5, -26, 13, 19.5, [4, 4, 0, 0]);
  g.roundRect(-6.5, 6.5, 13, 19.5, [0, 0, 4, 4]);
  g.fill();
}

function drawArrow(g: Ink, turn: number): void {
  g.rotate((turn * Math.PI) / 180);
  g.beginPath();
  g.moveTo(0, -27);
  g.lineTo(28, 18);
  g.lineTo(-28, 18);
  g.closePath();
  g.lineWidth = 9;
  g.lineJoin = "round";
  g.stroke();
  g.fill();
}

function drawPerson(g: Ink): void {
  g.scale(1.2, 1.2);
  g.beginPath();
  g.arc(0, -19, 17, 0, Math.PI * 2);
  g.fill();
  g.beginPath();
  g.moveTo(-32, 34);
  g.lineTo(-32, 28);
  g.bezierCurveTo(-32, -2, 32, -2, 32, 28);
  g.lineTo(32, 34);
  g.quadraticCurveTo(32, 38, 28, 38);
  g.lineTo(-28, 38);
  g.quadraticCurveTo(-32, 38, -32, 34);
  g.fill();
}

function drawRobot(g: Ink): void {
  g.scale(1.2, 1.2);
  g.beginPath();
  g.arc(0, -35, 6, 0, Math.PI * 2);
  g.fill();
  g.beginPath();
  g.rect(-2.5, -31, 5, 12);
  g.roundRect(-41, -6, 6, 20, 3);
  g.roundRect(35, -6, 6, 20, 3);
  g.fill();
  g.beginPath();
  g.roundRect(-31, -19, 62, 50, 14);
  for (const eye of [-13, 13]) {
    g.moveTo(eye + 7, 3);
    g.arc(eye, 3, 7, 0, Math.PI * 2);
  }
  g.roundRect(-13, 17, 26, 5, 2.5);
  g.fill("evenodd");
}

function drawLetter(g: Ink, letter: string): void {
  const px = letter === "A" || letter === "B" ? LETTER_PX.large : LETTER_PX.small;
  g.font = GLYPH_FONT.replace(`${LETTER_PX.large}px`, `${px}px`);
  g.textAlign = "center";
  g.textBaseline = "middle";
  g.fillText(letter, 0, px * 0.06);
}

const ICONS: Readonly<Record<string, (g: Ink) => void>> = {
  Up: (g) => drawArrow(g, 0),
  Right: (g) => drawArrow(g, 90),
  Down: (g) => drawArrow(g, 180),
  Left: (g) => drawArrow(g, -90),
  Select: drawMinus,
  Start: drawPlus,
  human: drawPerson,
  agent: drawRobot,
};

/** Draws one key's mark around 0,0 with y pointing down. */
export function drawGlyph(g: Ink, name: string, color: string): void {
  g.fillStyle = color;
  g.strokeStyle = color;
  const icon = ICONS[name];
  if (icon) icon(g);
  else drawLetter(g, name);
}

/** All marks in one picture for the shader: red for buttons, green for the player, blue for the agent. */
export function createGlyphAtlas(keys: readonly KeyShape[]): HTMLCanvasElement | null {
  const canvas = document.createElement("canvas");
  canvas.width = ATLAS.width * ATLAS_SCALE;
  canvas.height = ATLAS.height * ATLAS_SCALE;
  const g = canvas.getContext("2d");
  if (!g) return null;
  g.fillStyle = "#000";
  g.fillRect(0, 0, canvas.width, canvas.height);
  g.globalCompositeOperation = "lighter";
  const put = (key: KeyShape | undefined, name: string, color: string) => {
    if (!key) return;
    g.save();
    g.scale(ATLAS_SCALE, ATLAS_SCALE);
    g.translate(ATLAS.width / 2 + key.x * GLYPH_UNIT, ATLAS.height / 2 - key.y * GLYPH_UNIT);
    g.rotate(-key.angle);
    drawGlyph(g, name, color);
    g.restore();
  };
  for (const key of GAME_KEYS) put(key, key.name, "#f00");
  put(keys[OWNER_KEY], "human", "#0f0");
  put(keys[OWNER_KEY], "agent", "#00f");
  return canvas;
}
