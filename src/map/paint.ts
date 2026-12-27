import {
  type Camera,
  type Rect,
  ZOOM_MIN,
  around,
  grow,
  mapCorner,
  overlaps,
  squareRect,
  within,
} from "./camera";
import { markRect, placeRect, spriteRect, withSprite } from "./hit";
import { type MapLook, type MapMark, type Square, markKey, reachSquares } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";
import { type Lit, sameSquare } from "./place";

const canvasOf = (width: number, height: number) =>
  Object.assign(document.createElement("canvas"), { width, height });

const painted = new WeakMap<ImageData, HTMLCanvasElement>();
/** A picture on a canvas of its own, drawn once so that moving only has to copy it. */
export function paintPicture(image: ImageData): HTMLCanvasElement {
  const known = painted.get(image);
  if (known) return known;
  const picture = canvasOf(image.width, image.height);
  picture.getContext("2d")?.putImageData(image, 0, 0);
  painted.set(image, picture);
  return picture;
}

const arts = new WeakMap<DecodedMapImage, HTMLCanvasElement>();
/** Painted once, for the map and every small picture of it. */
export function paintArt(image: DecodedMapImage): HTMLCanvasElement {
  const known = arts.get(image);
  if (known) return known;
  const { widthPx, heightPx, pixels } = image;
  const art = canvasOf(widthPx, heightPx);
  if (typeof ImageData !== "undefined")
    art
      .getContext("2d")
      ?.putImageData(new ImageData(new Uint8ClampedArray(pixels), widthPx, heightPx), 0, 0);
  arts.set(image, art);
  return art;
}

type SightLine = Readonly<{ from: MapMark; to: Square }>;
/** Those on one square, who hide each other, and all that is painted of them. */
type Crowd = Readonly<{ count: number; painted: Rect; near: readonly Rect[] } & Square>;
/** Someone as the game has them, and where the changes put them. */
export type Move = Readonly<{ ghost: MapMark; to: Square }>;
/** Everything on the map, worked out before it moves. */
export interface Scene {
  readonly art: HTMLCanvasElement;
  /** From the bottom up. Whoever is picked is painted over them all, but keeps their place here. */
  readonly marks: readonly MapMark[];
  /** Those left out get a plain marker. */
  readonly sprites: ReadonlyMap<MapMark, HTMLCanvasElement>;
  readonly sight: readonly SightLine[];
  readonly crowds: readonly Crowd[];
  readonly picked: MapMark | undefined;
  readonly focused: MapMark | undefined;
  /** Of whoever is picked. The ghost has a sprite here, but is nobody to pick. */
  readonly move: Move | undefined;
}

/** People go from back to front, and doors, signs and items over them. */
export function composeScene(
  art: HTMLCanvasElement,
  look: MapLook | null,
  sprites: Scene["sprites"],
  picked: MapMark | undefined,
  focused: MapMark | undefined,
  move?: Move,
): Scene {
  // Whoever is first on a shared square is on top, so a click picks them first.
  const all = [...(look?.marks ?? [])].reverse();
  const isPerson = (mark: MapMark) => mark.kind === "person";
  const people = all.filter(isPerson).sort((a, b) => a.y - b.y);
  const marks = [...people, ...all.filter((mark) => !isPerson(mark))];
  const sight = marks.flatMap((from) =>
    (from.reach?.directions ?? []).flatMap((way) => {
      const reach = { squares: from.reach?.squares ?? 0, directions: [way] };
      const to = look && reachSquares(look, from, reach).at(-1);
      return to ? [{ from, to }] : [];
    }),
  );
  const crowds = new Map<string, Crowd>();
  for (const person of people) {
    const [{ x, y }, rect] = [person, markRect(person, sprites)];
    const { count, painted } = crowds.get(`${x},${y}`) ?? { count: 0, painted: rect };
    crowds.set(`${x},${y}`, { x, y, count: count + 1, painted: around(painted, rect), near: [] });
  }
  const shared = [...crowds.values()].flatMap((crowd) => {
    if (crowd.count < 2) return [];
    // As far as a number and the rings before it reach at the smallest zoom they are drawn at.
    const reach = grow(crowd.painted, (BADGE_PX + RINGS_PX) / ZOOM_MIN);
    const others = marks.filter((mark) => mark.x !== crowd.x || mark.y !== crowd.y);
    const near = others.map((mark) => (isPerson(mark) ? markRect(mark, sprites) : placeRect(mark)));
    return [{ ...crowd, near: near.filter((rect) => overlaps(rect, reach)) }];
  });
  return { art, marks, sprites, sight, crowds: shared, picked, focused, move };
}

const [LIGHT, SHADE] = ["rgba(255, 255, 255, 0.85)", "rgba(12, 14, 18, 0.7)"];
const BADGE_PX = 12;
const FILL_ANGLE = Math.PI / 18;
/** How far out the middle of the pick's ring and of the focus ring are, and the room both need. */
const [PICK_PX, FOCUS_PX] = [2, 6];
export const RINGS_PX = FOCUS_PX + 2;
/** How far past a sprite the ring of what the agent read goes, on top of what is round about it. */
const READ_PX = 3;
/** How far apart the dots of a path are, and how long and wide its point is. */
const [DOTS_PX, TIP_PX, TIP_HALF_PX] = [8, 7, 5];

/** Strokes twice, dark and then in `colour`, so that it shows on any art. */
function edged(ctx: CanvasRenderingContext2D, colour: string, width: number, stroke: () => void) {
  for (const [style, lineWidth] of [[SHADE, width + 2] as const, [colour, width] as const]) {
    ctx.strokeStyle = style;
    ctx.lineWidth = lineWidth;
    stroke();
  }
}

/** How dark the map gets around what is followed. It stays clear enough to pick someone there. */
const DIM = 0.5;

/** A change that is over, and is only a drawing by now. */
export interface Past {
  readonly move?: Move | undefined;
  /** How far the project's colour is across whoever was saved, and how much of it all is left. */
  readonly fill: number;
  readonly left: number;
}

/** Where a point is at the edge of the stage, and which way it looks. */
export type EdgeArrow = Readonly<{ x: number; y: number; angle: number }>;
/** How large the disc of an edge arrow is, from its middle. */
export const ARROW_PX = 13;

/** Someone as a suggestion would have them. */
export interface Suggested {
  readonly from: Square | null;
  readonly to: Square | null;
  readonly mark: MapMark;
  readonly sprite: HTMLCanvasElement | undefined;
  /** How much of it is there, from 0 to 1. */
  readonly by: number;
  /** Pointed at, so it goes over the others and isn't dimmed. */
  readonly isBright: boolean;
  /** The one that is meant when several are bright, so its outline is wider. */
  readonly isLit?: boolean;
  /** How many others have their outline around the same square, inside this one. */
  readonly nth: number;
}
/** How far out the outline of a suggestion is past what is there, and how far apart two are. */
const [OUTLINE_PX, APART_PX] = [3, 5];
/** As many boxes go around each other on one square. Two say that there are several. */
const MOST_NESTED = 2;

/** A numbered point or area, and what it is on in the map's own pixels. */
export interface PaintedPoint {
  readonly n: number;
  readonly rect: Rect;
  /** It is over the head of someone, and not in the middle of a square. */
  readonly isSomeone: boolean;
  /** Marks a multi-square rectangular area rather than a single person or square. */
  readonly isArea?: boolean;
  /** Its chip or number is hovered or focused in the message or points bar. */
  readonly isLit?: boolean;
  /** Which of how many on one square it is. */
  readonly nth: number;
  readonly of: number;
}
/** How large the disc of a point is, how long its tip is, and how far that stays off a head. */
export const DISC_PX = 10;
const [STEM_PX, OFF_PX] = [7, 3];

export interface PointPinLayout {
  readonly box: readonly [x: number, y: number, w: number, h: number];
  readonly disc: Readonly<{ x: number; y: number }>;
  readonly tip: Readonly<{ x: number; y: number }> | null;
}

/** Shared canvas-space layout for a painted point or area, used by both painting and hit testing. */
export function pointPinLayout(
  point: PaintedPoint,
  corner: Readonly<{ x: number; y: number }>,
  zoom: number,
  size: Pick<Rect, "w" | "h">,
): PointPinLayout | null {
  const { rect, isSomeone, isArea, nth, of } = point;
  const x = corner.x + rect.x * zoom;
  const y = corner.y + rect.y * zoom;
  const w = rect.w * zoom;
  const h = rect.h * zoom;
  if (x + w <= 0 || y + h <= 0 || x >= size.w || y >= size.h) return null;
  const inside = (at: number, end: number) =>
    Math.min(end - DISC_PX - 1, Math.max(DISC_PX + 1, at));
  if (isArea) {
    return {
      box: [x, y, w, h],
      disc: { x: inside(x, size.w), y: inside(y, size.h) },
      tip: null,
    };
  }
  const far = STEM_PX + DISC_PX;
  const [over, under] = isSomeone ? [y - OFF_PX, y + h + OFF_PX] : [y + h / 2, y + h / 2];
  // Below them where there is no room above.
  const isUnder = over - far < DISC_PX + 1;
  const tip = { x: x + w / 2, y: isUnder ? under : over };
  const atX = inside(tip.x + (nth - (of - 1) / 2) * (2 * DISC_PX + 2), size.w);
  const atY = inside(tip.y + (isUnder ? far : -far), size.h);
  return { box: [x, y, w, h], disc: { x: atX, y: atY }, tip };
}

interface Painted {
  /** How far from their square whoever is picked still is, in squares. */
  readonly lag?: Square | undefined;
  /** Which parts of whoever is picked are pointed at in the editor. */
  readonly lit?: readonly Lit[] | undefined;
  /** Of all of the canvas, which can go on past what is clear. */
  readonly size?: Pick<Rect, "w" | "h"> | undefined;
  /** What is left of a change that was just saved or discarded. */
  readonly past?: Past | undefined;
  /** The part of the map that keeps its light, and how far the rest has lost it, from 0 to 1. */
  readonly dim?: Readonly<{ rect: Rect; by: number }> | undefined;
  /** What the agent read last, and how much of its ring is there, from 0 to 1. */
  readonly read?: Readonly<{ at: MapMark | Square; by: number }> | undefined;
  /** What waits for an answer. */
  readonly suggested?: readonly Suggested[] | undefined;
  /** What you point at for your message. */
  readonly points?: readonly PaintedPoint[] | undefined;
  /** Live rectangular area preview while dragging or stretching by keyboard. */
  readonly draftArea?: Rect | undefined;
  /** Keyboard pointing cursor square on the map. */
  readonly cursor?: Square | undefined;
  /** Points to what the agent means, while that is out of view. */
  readonly arrow?: EdgeArrow | undefined;
}

/** How a path is drawn: how much of it, how wide its dots are, and how far it ends from a square. */
interface PathStyle {
  readonly by: number;
  readonly wide: number;
  /** Of whoever stands at its end, in the map's own pixels. */
  readonly high: number;
  readonly gap: number;
  /** Only the outline of its point, as nothing is decided. */
  readonly isClear?: boolean;
}

/** White on a dark disc, as it can lie over any art and any person. */
function paintArrow(ctx: CanvasRenderingContext2D, { x, y, angle }: EdgeArrow) {
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(angle);
  ctx.beginPath();
  ctx.arc(0, 0, ARROW_PX, 0, 2 * Math.PI);
  ctx.fillStyle = "rgb(12, 14, 18)";
  ctx.fill();
  ctx.strokeStyle = "white";
  ctx.lineWidth = 1.5;
  ctx.stroke();
  // With a shaft, as the three corners of a triangle look much alike.
  ctx.beginPath();
  ctx.moveTo(-7, 0);
  ctx.lineTo(7, 0);
  ctx.moveTo(2, -5);
  ctx.lineTo(7, 0);
  ctx.lineTo(2, 5);
  ctx.lineWidth = 2.5;
  ctx.stroke();
  ctx.restore();
}

/** Draws what the camera sees, on a canvas as large as its space. `density` is screen pixels for each CSS pixel. */
export function paintMap(
  canvas: HTMLCanvasElement,
  scene: Scene,
  camera: Camera,
  clear: Rect,
  density: number,
  {
    lag = { x: 0, y: 0 },
    lit = [],
    size = clear,
    dim,
    past,
    arrow,
    read,
    suggested = [],
    points = [],
    draftArea,
    cursor,
  }: Painted = {},
): void {
  const [width, height] = [size.w * density, size.h * density].map(Math.round);
  if (canvas.width !== width || canvas.height !== height) {
    Object.assign(canvas, { width, height });
    canvas.style.width = `${canvas.width / density}px`;
    canvas.style.height = `${canvas.height / density}px`;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const { art, picked, focused, move } = scene;
  const { zoom } = camera;
  const corner = mapCorner(camera, clear);
  ctx.setTransform(density, 0, 0, density, 0, 0);
  ctx.clearRect(0, 0, canvas.width / density, canvas.height / density);
  // Sharp pixels, until so many would be dropped that the art can't be read.
  ctx.imageSmoothingEnabled = zoom < ZOOM_MIN;
  ctx.imageSmoothingQuality = "medium";
  ctx.lineJoin = "round";
  ctx.drawImage(art, corner.x, corner.y, art.width * zoom, art.height * zoom);

  const box = METATILE_PX * zoom;
  const lead = getComputedStyle(canvas).color;
  const left = (x: number) => corner.x + x * box;
  const top = (y: number) => corner.y + y * box;

  /** A part of the map on the canvas, with some screen pixels around it. */
  const onCanvas = (rect: Rect, by = 0) => {
    const { x, y, w, h } = grow(rect, by / zoom);
    return [corner.x + x * zoom, corner.y + y * zoom, w * zoom, h * zoom] as const;
  };

  /** Something of whoever is picked. Lit it is wider with a white core, so not only in colour. */
  const strokeOwn = (as: Lit, width: number, stroke: () => void) => {
    const isLit = lit.includes(as);
    edged(ctx, lead, isLit ? width + 2 : width, stroke);
    if (!isLit) return;
    ctx.strokeStyle = "white";
    ctx.lineWidth = 1.5;
    stroke();
  };
  const paintSight = (lines: readonly SightLine[], isMine: boolean) => {
    if (lines.length === 0) return;
    ctx.beginPath();
    for (const { from, to } of lines) {
      const [dx, dy] = [Math.sign(to.x - from.x), Math.sign(to.y - from.y)];
      const [endX, endY] = [to.x + 0.5 + dx * 0.3, to.y + 0.5 + dy * 0.3];
      ctx.moveTo(left(from.x + 0.5 + dx * 0.5), top(from.y + 0.5 + dy * 0.5));
      ctx.lineTo(left(endX), top(endY));
      // A bar where it ends. One behind their own head sticks out on both sides of it.
      const head = scene.sprites.get(from);
      const hides = dy < 0 && head && top(endY) > top(from.y + 1) - head.height * zoom;
      const half = hides ? head.width / METATILE_PX / 2 + (RINGS_PX + 2) / box : 0.25;
      ctx.moveTo(left(endX - dy * half), top(endY - dx * half));
      ctx.lineTo(left(endX + dy * half), top(endY + dx * half));
    }
    if (isMine) strokeOwn("sight", 3, () => ctx.stroke());
    else edged(ctx, LIGHT, 1, () => ctx.stroke());
  };
  const linesOf = (mine: boolean) => scene.sight.filter(({ from }) => (from === picked) === mine);

  /** The project's colour goes across, with the edge that a Fill has everywhere. */
  const paintFill = ([x, y, w, h]: ReturnType<typeof onCanvas>, by: number, left: number) => {
    const [across, down] = [Math.cos(FILL_ANGLE), Math.sin(FILL_ANGLE)];
    const length = w * across + h * down;
    const fill = ctx.createLinearGradient(x, y, x + length * across, y + length * down);
    const edge = Math.min(1, by);
    fill.addColorStop(edge, lead);
    fill.addColorStop(edge, "transparent");
    ctx.globalAlpha = left;
    ctx.fillStyle = fill;
    ctx.fillRect(x, y, w, h);
  };
  const paintMark = (mark: MapMark) => {
    const isPerson = mark.kind === "person";
    const ring = isPerson
      ? onCanvas(markRect(mark, scene.sprites), PICK_PX)
      : onCanvas(placeRect(mark));
    if (mark === picked) {
      // Around the whole sprite and before it, so that nothing covers who it is.
      ctx.globalAlpha = 0.22;
      ctx.fillStyle = lead;
      ctx.fillRect(...ring);
      if (past?.fill) paintFill(ring, past.fill, past.left);
      ctx.globalAlpha = 1;
      strokeOwn("look", 2, () => ctx.strokeRect(...ring));
    }
    const sprite = scene.sprites.get(mark);
    if (sprite) ctx.drawImage(sprite, ...onCanvas(spriteRect(mark, sprite)));
    else if (isPerson) {
      ctx.beginPath();
      ctx.arc(left(mark.x + 0.5), top(mark.y + 0.5), box * 0.3, 0, 2 * Math.PI);
      ctx.fillStyle = LIGHT;
      ctx.fill();
      edged(ctx, LIGHT, 1, () => ctx.stroke());
    } else if (mark !== picked) edged(ctx, LIGHT, 1, () => ctx.strokeRect(...ring));
  };

  /** Faint, and under everyone who is there now. */
  const paintGhost = (ghost: MapMark) => {
    ctx.globalAlpha = 0.5 * shows;
    paintMark(ghost);
    ctx.globalAlpha = 1;
  };
  /** Only the corners, as nobody is there any more. Doors and signs have a whole box. */
  const paintCorners = (ghost: MapMark) => {
    const [x, y, w, h] = onCanvas(markRect(ghost, scene.sprites));
    ctx.globalAlpha = shows;
    const arm = Math.min(8, Math.max(2, Math.min(w, h) / 4));
    ctx.beginPath();
    for (const [atX, inX] of [[x, arm] as const, [x + w, -arm] as const])
      for (const [atY, inY] of [[y, arm] as const, [y + h, -arm] as const]) {
        ctx.moveTo(atX + inX, atY);
        ctx.lineTo(atX, atY);
        ctx.lineTo(atX, atY + inY);
      }
    edged(ctx, LIGHT, 2, () => ctx.stroke());
    ctx.globalAlpha = 1;
  };
  /** Dots across, then down, and a point at the new place. A line of sight is never dotted. */
  const paintPath = (
    { ghost, to }: Pick<Move, "to"> & { readonly ghost: Square },
    { by, wide, high, gap, isClear = false }: PathStyle,
  ) => {
    const [across, down] = [Math.sign(to.x - ghost.x), Math.sign(to.y - ghost.y)];
    const [firstX, firstY] = across ? [across, 0] : [0, down];
    const [lastX, lastY] = down ? [0, down] : [across, 0];
    // From above, the point would be behind the head of whoever stands there.
    const head = down > 0 ? high / METATILE_PX : 1;
    const start = [left(ghost.x + 0.5 + firstX / 2), top(ghost.y + 0.5 + firstY / 2)] as const;
    const end = [left(to.x + 0.5 - lastX / 2), top(to.y + 0.5 - lastY * (head - 0.5))] as const;
    const from = across && down ? ([end[0], start[1]] as const) : start;
    const whole = (end[0] - from[0]) * lastX + (end[1] - from[1]) * lastY;
    const length = Math.max(0, whole - gap);
    const along = (by: number, aside = 0) =>
      [from[0] + lastX * by + lastY * aside, from[1] + lastY * by + lastX * aside] as const;
    ctx.globalAlpha = by;
    ctx.beginPath();
    ctx.moveTo(...start);
    ctx.lineTo(...from);
    ctx.lineTo(...along(Math.max(0, length - TIP_PX)));
    ctx.lineCap = "round";
    ctx.setLineDash([0.1, DOTS_PX]);
    edged(ctx, LIGHT, wide, () => ctx.stroke());
    ctx.setLineDash([]);
    ctx.lineCap = "butt";
    ctx.beginPath();
    ctx.moveTo(...along(length));
    ctx.lineTo(...along(length - TIP_PX, TIP_HALF_PX));
    ctx.lineTo(...along(length - TIP_PX, -TIP_HALF_PX));
    ctx.closePath();
    edged(ctx, LIGHT, 1, () => ctx.stroke());
    ctx.fillStyle = "white";
    if (!isClear) ctx.fill();
    ctx.globalAlpha = 1;
  };
  /** An empty box where they will be. */
  const paintGoal = (to: Square) => {
    const box = onCanvas(squareRect(to));
    ctx.globalAlpha = 0.22;
    ctx.fillStyle = lead;
    ctx.fillRect(...box);
    ctx.globalAlpha = 1;
    edged(ctx, lead, 2, () => ctx.strokeRect(...box));
  };
  /** Whether whoever is picked is painted on a square, or nearly. */
  const isNear = ({ x, y }: Square) =>
    picked !== undefined &&
    Math.max(Math.abs(picked.x + lag.x - x), Math.abs(picked.y + lag.y - y)) < 0.5;
  const way = move ?? past?.move;
  const ghost = way && !isNear(way.ghost) ? way.ghost : undefined;
  /** How much of the ghost and path is left. */
  const shows = move ? 1 : (past?.left ?? 1);

  const paintFocus = () => {
    if (!focused) return;
    const [x, y, w, h] = onCanvas(markRect(focused, scene.sprites), FOCUS_PX);
    // Pushed inside where the stage would cut it off, and in another colour than the pick's.
    const [fromX, fromY] = [Math.max(2, x), Math.max(2, y)];
    const [wide, high] = [Math.min(size.w - 2, x + w) - fromX, Math.min(size.h - 2, y + h) - fromY];
    if (wide > 0 && high > 0)
      edged(ctx, "white", 2, () => ctx.strokeRect(fromX, fromY, wide, high));
  };

  const isOn = ({ x, y }: Square, mark: MapMark | undefined) => mark?.x === x && mark.y === y;
  /** Beside the head and past any ring, on the first side that is inside the stage and free. */
  const paintCount = (crowd: Crowd) => {
    const onMap = (x: number, y: number, w: number, h: number): Rect => ({
      x: (x - corner.x) / zoom,
      y: (y - corner.y) / zoom,
      w: w / zoom,
      h: h / zoom,
    });
    if (!overlaps(crowd.painted, onMap(0, 0, size.w, size.h))) return;
    const by = isOn(crowd, focused) ? RINGS_PX : isOn(crowd, picked) ? PICK_PX + 2 : 0;
    const [x, y, w, h] = onCanvas(crowd.painted, by);
    const beside = Math.max(0, Math.min(y, size.h - BADGE_PX));
    const sides = [
      [x + w, beside],
      [x - BADGE_PX, beside],
      [x + (w - BADGE_PX) / 2, y - BADGE_PX],
      [x + (w - BADGE_PX) / 2, y + h],
    ] as const;
    const inside = sides.filter(
      ([atX, atY]) => atX >= 0 && atX + BADGE_PX <= size.w && atY >= 0 && atY + BADGE_PX <= size.h,
    );
    const isFree = ([atX, atY]: (typeof sides)[number]) =>
      !crowd.near.some((rect) => overlaps(rect, onMap(atX, atY, BADGE_PX, BADGE_PX)));
    const [atX, atY] = inside.find(isFree) ?? inside[0] ?? sides[0];
    ctx.font = `600 ${BADGE_PX - 2}px sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = "rgb(12, 14, 18)";
    ctx.fillRect(atX, atY, BADGE_PX, BADGE_PX);
    ctx.fillStyle = "white";
    ctx.fillText(`${crowd.count}`, atX + BADGE_PX / 2, atY + BADGE_PX / 2);
  };
  /** Only on the map, as whatever is beside it must keep its colour. */
  const paintDim = () => {
    if (!dim?.by) return;
    const map = { x: 0, y: 0, w: art.width, h: art.height };
    ctx.beginPath();
    ctx.rect(...onCanvas(map));
    ctx.rect(...onCanvas(within(dim.rect, map)));
    ctx.fillStyle = `rgba(12, 14, 18, ${(DIM * dim.by).toFixed(3)})`;
    ctx.fill("evenodd");
  };
  /** Round and thin, as every box here says something else. */
  const paintRead = (at: MapMark | Square, by: number) => {
    const rect =
      "kind" in at && at.kind === "person" ? markRect(at, scene.sprites) : squareRect(at);
    const [x, y, w, h] = onCanvas(rect);
    ctx.globalAlpha = by;
    ctx.beginPath();
    ctx.ellipse(x + w / 2, y + h / 2, w * 0.6 + READ_PX, h * 0.6 + READ_PX, 0, 0, 2 * Math.PI);
    edged(ctx, "white", 1.5, () => ctx.stroke());
    ctx.globalAlpha = 1;
  };
  /** Dashed and never filled, as nothing is decided. Past every ring that is on that square. */
  const paintSuggested = (each: Suggested) => {
    const { from, to, mark, sprite, by, isBright, isLit, nth } = each;
    const wide = 1 + 1.5 * by + (isLit ? 1.5 : 0);
    // The same faint path or ghost again and again would look bright.
    const isAgain =
      !isBright &&
      suggested
        .slice(0, suggested.indexOf(each))
        .some((other) => markKey(other.mark) === markKey(mark) && sameSquare(other.mark, mark));
    const isOwn = isOn(mark, picked) || isOn(mark, move?.ghost);
    const ring = isOn(mark, focused) ? RINGS_PX : isOwn ? PICK_PX + 2 : 0;
    const out = ring + OUTLINE_PX + Math.min(nth, MOST_NESTED - 1) * APART_PX;
    const rect = withSprite(mark, sprite);
    if (from && to && !isAgain && !sameSquare(from, to))
      paintPath({ ghost: from, to }, { by, wide: 2, high: rect.h, gap: out + 2, isClear: true });
    // Over someone who stands there, it would only blur the two until it is pointed at.
    const there = scene.marks.find((other) => isOn(mark, other));
    if (sprite && to && !isAgain && (!there || (isBright && scene.sprites.get(there) !== sprite))) {
      ctx.globalAlpha = 0.7 * by;
      ctx.drawImage(sprite, ...onCanvas(spriteRect(mark, sprite)));
    }
    const [x, y, w, h] = onCanvas(rect, out);
    const dash = Math.min(6, Math.max(2, Math.min(w, h) / 6));
    ctx.globalAlpha = by;
    ctx.setLineDash([dash, dash * 0.8]);
    const isLeftOut = nth >= MOST_NESTED && !isBright;
    if (!isLeftOut) edged(ctx, "white", wide, () => ctx.strokeRect(x, y, w, h));
    if (!to && !isLeftOut) {
      // Struck out, as it takes them away.
      ctx.beginPath();
      ctx.moveTo(x, y + h);
      ctx.lineTo(x + w, y);
      edged(ctx, "white", wide, () => ctx.stroke());
    }
    ctx.setLineDash([]);
    ctx.globalAlpha = 1;
  };
  /** A dashed rectangular preview while dragging or stretching an area. */
  const paintDraftArea = (rect: Rect) => {
    const [x, y, w, h] = onCanvas(rect);
    ctx.fillStyle = "rgba(255, 255, 255, 0.14)";
    ctx.fillRect(x, y, w, h);
    ctx.setLineDash([6, 4]);
    edged(ctx, "white", 2, () => ctx.strokeRect(x, y, w, h));
    ctx.setLineDash([]);
  };
  /** Visible square cursor for keyboard pointing. */
  const paintCursor = (at: Square) => {
    const [x, y, w, h] = onCanvas(squareRect(at));
    edged(ctx, "white", 2, () => ctx.strokeRect(x, y, w, h));
    const [cx, cy, arm] = [x + w / 2, y + h / 2, Math.min(5, Math.max(2, Math.min(w, h) / 4))];
    ctx.beginPath();
    ctx.moveTo(cx - arm, cy);
    ctx.lineTo(cx + arm, cy);
    ctx.moveTo(cx, cy - arm);
    ctx.lineTo(cx, cy + arm);
    edged(ctx, "white", 1.5, () => ctx.stroke());
  };
  /** A white disc with a dark edge, and for areas a dashed frame around its squares. */
  const paintPoint = (point: PaintedPoint) => {
    const layout = pointPinLayout(point, corner, zoom, size);
    if (!layout) return;
    const { n, isArea, isLit } = point;
    const {
      box: [x, y, w, h],
      disc,
      tip,
    } = layout;
    if (isArea) {
      ctx.fillStyle = `rgba(255, 255, 255, ${isLit ? "0.22" : "0.10"})`;
      ctx.fillRect(x, y, w, h);
      ctx.setLineDash([6, 4]);
      edged(ctx, "white", isLit ? 3.5 : 2, () => ctx.strokeRect(x, y, w, h));
      ctx.setLineDash([]);
    } else if (isLit) {
      edged(ctx, "white", 2.5, () => ctx.strokeRect(x, y, w, h));
    }
    if (isLit) {
      ctx.beginPath();
      ctx.arc(disc.x, disc.y, DISC_PX + 3, 0, 2 * Math.PI);
      edged(ctx, "white", 2, () => ctx.stroke());
    }
    ctx.beginPath();
    if (tip) {
      const side = Math.atan2(tip.y - disc.y, tip.x - disc.x);
      ctx.arc(disc.x, disc.y, DISC_PX, side + Math.PI / 5, side - Math.PI / 5);
      ctx.lineTo(tip.x, tip.y);
      ctx.closePath();
    } else {
      ctx.arc(disc.x, disc.y, DISC_PX, 0, 2 * Math.PI);
    }
    edged(ctx, "rgb(12, 14, 18)", 2, () => ctx.stroke());
    ctx.fillStyle = "white";
    ctx.fill();
    ctx.font = "600 13px sans-serif";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = "rgb(12, 14, 18)";
    ctx.fillText(`${n}`, disc.x, disc.y + 0.5);
  };
  // Smaller squares have no room for a number that can be read.
  const crowds = zoom < ZOOM_MIN ? [] : scene.crowds;

  paintSight(linesOf(false), false);
  if (ghost) paintGhost(ghost);
  for (const mark of scene.marks) if (mark !== picked) paintMark(mark);
  for (const crowd of crowds) if (!isOn(crowd, picked)) paintCount(crowd);
  const isOver = (each: Suggested) => each.isBright || (!each.to && isOn(each.mark, picked));
  for (const each of suggested) if (!isOver(each)) paintSuggested(each);
  paintDim();
  if (focused !== picked) paintFocus();
  // Whoever is picked goes over everyone, and over the numbers and the focus ring beside them.
  const follow = () => ctx.translate(lag.x * box, lag.y * box);
  const stay = () => ctx.setTransform(density, 0, 0, density, 0, 0);
  follow();
  paintSight(linesOf(true), true);
  stay();
  if (move && !isNear(move.to)) paintGoal(move.to);
  if (ghost) paintCorners(ghost);
  if (way) {
    // Up to the ring of whoever stands there, which is painted over it.
    const own = { by: shows, wide: lit.includes("place") ? 5 : 3, gap: PICK_PX + 2 };
    paintPath(way, { ...own, high: picked ? markRect(picked, scene.sprites).h : METATILE_PX });
  }
  follow();
  if (picked) paintMark(picked);
  if (focused === picked) paintFocus();
  stay();
  for (const each of suggested) if (isOver(each)) paintSuggested(each);
  // The square itself, over whoever stands there.
  const square = move?.to ?? picked;
  if (square && lit.includes("place"))
    strokeOwn("place", 2, () => ctx.strokeRect(...onCanvas(squareRect(square))));
  for (const crowd of crowds) if (isOn(crowd, picked)) paintCount(crowd);
  if (read) paintRead(read.at, read.by);
  if (draftArea) paintDraftArea(draftArea);
  if (cursor) paintCursor(cursor);
  for (const point of points) paintPoint(point);
  if (arrow) paintArrow(ctx, arrow);
}

/** Tells when the window moves to a screen of another density, which may not change its size. */
export function watchDensity(changed: () => void): () => void {
  let screen: MediaQueryList | undefined;
  const watch = () => {
    screen?.removeEventListener("change", onChange);
    screen = window.matchMedia?.(`(resolution: ${window.devicePixelRatio}dppx)`);
    screen?.addEventListener("change", onChange);
  };
  const onChange = () => {
    watch();
    changed();
  };
  watch();
  return () => screen?.removeEventListener("change", onChange);
}

/** Repaints while the project's colour or the theme changes, as a canvas doesn't by itself. */
export function watchColour(canvas: HTMLElement, repaint: () => void): () => void {
  const themed = canvas.closest("[data-theme]") ?? document.documentElement;
  let raf = 0;
  const flow = () => {
    repaint();
    // The colour takes a moment to arrive, so it is followed until it has.
    raf = themed.getAnimations?.().length ? requestAnimationFrame(flow) : 0;
  };
  const observer = new MutationObserver(() => {
    cancelAnimationFrame(raf);
    flow();
  });
  observer.observe(themed, { attributeFilter: ["data-theme", "data-scheme"] });
  return () => {
    observer.disconnect();
    cancelAnimationFrame(raf);
  };
}
