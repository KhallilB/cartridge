import { type Camera, type Rect, ZOOM_MIN, mapCorner } from "./camera";
import { type MapLook, type MapMark, type Square, reachSquares } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";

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

export function paintArt({ widthPx, heightPx, pixels }: DecodedMapImage): HTMLCanvasElement {
  if (typeof ImageData === "undefined") return canvasOf(widthPx, heightPx);
  return paintPicture(new ImageData(new Uint8ClampedArray(pixels), widthPx, heightPx));
}

type SightLine = Readonly<{ from: MapMark; to: Square }>;
/** Everything on the map, worked out before it moves. */
export interface Scene {
  readonly art: HTMLCanvasElement;
  /** In the order they are drawn. */
  readonly marks: readonly MapMark[];
  /** Those left out get a plain marker. */
  readonly sprites: ReadonlyMap<MapMark, HTMLCanvasElement>;
  readonly sight: readonly SightLine[];
  /** Squares with several people, who hide each other. */
  readonly crowds: readonly (Square & { readonly count: number })[];
  readonly picked: MapMark | undefined;
  readonly focused: MapMark | undefined;
}

/** Nearer people cover those behind, but nobody covers a door, a sign or whoever is picked. */
export function composeScene(
  art: HTMLCanvasElement,
  look: MapLook | null,
  sprites: Scene["sprites"],
  picked: MapMark | undefined,
  focused: MapMark | undefined,
): Scene {
  const all = look?.marks ?? [];
  const isPerson = (mark: MapMark) => mark.kind === "person";
  // Whoever a click picks first on a shared square is the one on top.
  const people = [...all.filter(isPerson)].reverse().sort((a, b) => a.y - b.y);
  const places = all.filter((mark) => !isPerson(mark));
  const marks = [...people, ...places].filter((mark) => mark !== picked).concat(picked ?? []);
  const sight = marks.flatMap((from) =>
    (from.reach?.directions ?? []).flatMap((way) => {
      const reach = { squares: from.reach?.squares ?? 0, directions: [way] };
      const to = look && reachSquares(look, from, reach).at(-1);
      return to ? [{ from, to }] : [];
    }),
  );
  const crowds = new Map<string, Square & { count: number }>();
  for (const { x, y } of people) {
    const count = (crowds.get(`${x},${y}`)?.count ?? 0) + 1;
    crowds.set(`${x},${y}`, { x, y, count });
  }
  const shared = [...crowds.values()].filter(({ count }) => count > 1);
  return { art, marks, sprites, sight, crowds: shared, picked, focused };
}

const [LIGHT, SHADE] = ["rgba(255, 255, 255, 0.85)", "rgba(12, 14, 18, 0.7)"];
const BADGE_PX = 12;

/** Strokes twice, dark and then in `colour`, so that it shows on any art. */
function edged(ctx: CanvasRenderingContext2D, colour: string, width: number, stroke: () => void) {
  for (const [style, lineWidth] of [[SHADE, width + 2] as const, [colour, width] as const]) {
    ctx.strokeStyle = style;
    ctx.lineWidth = lineWidth;
    stroke();
  }
}

/** Draws what the camera sees, on a canvas as large as its space. `density` is screen pixels for each CSS pixel. */
export function paintMap(
  canvas: HTMLCanvasElement,
  scene: Scene,
  camera: Camera,
  clear: Rect,
  density: number,
): void {
  const [width, height] = [clear.w * density, clear.h * density].map(Math.round);
  if (canvas.width !== width || canvas.height !== height) {
    Object.assign(canvas, { width, height });
    canvas.style.width = `${canvas.width / density}px`;
    canvas.style.height = `${canvas.height / density}px`;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const { art, picked, focused } = scene;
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

  const paintSight = (lines: readonly SightLine[], colour: string, width: number) => {
    if (lines.length === 0) return;
    ctx.beginPath();
    for (const { from, to } of lines) {
      const [dx, dy] = [Math.sign(to.x - from.x), Math.sign(to.y - from.y)];
      const [endX, endY] = [to.x + 0.5 + dx * 0.3, to.y + 0.5 + dy * 0.3];
      ctx.moveTo(left(from.x + 0.5 + dx * 0.5), top(from.y + 0.5 + dy * 0.5));
      ctx.lineTo(left(endX), top(endY));
      // A bar where it ends, so it can't be taken for part of the art.
      ctx.moveTo(left(endX - dy * 0.25), top(endY - dx * 0.25));
      ctx.lineTo(left(endX + dy * 0.25), top(endY + dx * 0.25));
    }
    edged(ctx, colour, width, () => ctx.stroke());
  };
  const linesOf = (mine: boolean) => scene.sight.filter(({ from }) => (from === picked) === mine);
  paintSight(linesOf(false), LIGHT, 1);
  paintSight(linesOf(true), lead, 3);

  for (const mark of scene.marks) {
    const isPerson = mark.kind === "person";
    // Only people fill their square, so a door or a sign reads as something smaller.
    const inset = isPerson ? Math.min(1, box / 4) : box / 4;
    const size = box - 2 * inset;
    const ring = [left(mark.x) + inset, top(mark.y) + inset, size, size] as const;
    if (mark === picked) {
      ctx.globalAlpha = 0.22;
      ctx.fillStyle = lead;
      ctx.fillRect(...ring);
      ctx.globalAlpha = 1;
    }
    const sprite = scene.sprites.get(mark);
    if (sprite) {
      // On the bottom of its square and in the middle, on whole pixels of the art.
      const x = left(mark.x) + Math.round((METATILE_PX - sprite.width) / 2) * zoom;
      const y = top(mark.y + 1) - sprite.height * zoom;
      ctx.drawImage(sprite, x, y, sprite.width * zoom, sprite.height * zoom);
    } else if (isPerson) {
      ctx.beginPath();
      ctx.arc(left(mark.x + 0.5), top(mark.y + 0.5), box * 0.3, 0, 2 * Math.PI);
      ctx.fillStyle = LIGHT;
      ctx.fill();
      edged(ctx, LIGHT, 1, () => ctx.stroke());
    } else if (mark !== picked) edged(ctx, LIGHT, 1, () => ctx.strokeRect(...ring));
    if (mark === picked) edged(ctx, lead, 2, () => ctx.strokeRect(...ring));
  }

  if (box >= METATILE_PX) {
    ctx.font = `600 ${BADGE_PX - 2}px sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    for (const { x, y, count } of scene.crowds) {
      // Partly outside the square, to leave the person and the pick's ring in view.
      const [atX, atY] = [left(x + 1) - BADGE_PX / 3, top(y + 1) - BADGE_PX / 3];
      ctx.fillStyle = "rgb(12, 14, 18)";
      ctx.fillRect(atX - BADGE_PX / 2, atY - BADGE_PX / 2, BADGE_PX, BADGE_PX);
      ctx.fillStyle = "white";
      ctx.fillText(`${count}`, atX, atY);
    }
  }
  if (!focused) return;
  // Around the pick's own ring and not in its colour, and pushed inside where the stage would cut it off.
  const [x, y] = [Math.max(2, left(focused.x) - 3), Math.max(2, top(focused.y) - 3)];
  const [right, bottom] = [left(focused.x + 1) + 3, top(focused.y + 1) + 3];
  const [w, h] = [Math.min(clear.w - 2, right) - x, Math.min(clear.h - 2, bottom) - y];
  if (w > 0 && h > 0) edged(ctx, "white", 2, () => ctx.strokeRect(x, y, w, h));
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
