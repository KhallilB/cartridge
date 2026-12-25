import { type Camera, type Rect, ZOOM_MIN, mapCorner } from "./camera";
import type { MapMark } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";

/** The map's art, drawn once so that moving only has to copy it. */
export function paintArt({ widthPx, heightPx, pixels }: DecodedMapImage): HTMLCanvasElement {
  const art = Object.assign(document.createElement("canvas"), { width: widthPx, height: heightPx });
  const ctx = art.getContext("2d");
  if (ctx && typeof ImageData !== "undefined")
    ctx.putImageData(new ImageData(new Uint8ClampedArray(pixels), widthPx, heightPx), 0, 0);
  return art;
}

export interface Scene {
  readonly art: HTMLCanvasElement;
  readonly marks: readonly MapMark[];
  readonly picked: MapMark | undefined;
}

/** Draws what the camera sees, on a canvas as large as its space. `density` is screen pixels for each CSS pixel. */
export function paintMap(
  canvas: HTMLCanvasElement,
  { art, marks, picked }: Scene,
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
  const { zoom } = camera;
  const corner = mapCorner(camera, clear);
  ctx.setTransform(density, 0, 0, density, 0, 0);
  ctx.clearRect(0, 0, canvas.width / density, canvas.height / density);
  // Sharp pixels, until so many would be dropped that the art can't be read.
  ctx.imageSmoothingEnabled = zoom < ZOOM_MIN;
  ctx.imageSmoothingQuality = "medium";
  ctx.drawImage(art, corner.x, corner.y, art.width * zoom, art.height * zoom);

  const box = METATILE_PX * zoom;
  const lead = getComputedStyle(canvas).color;
  // Whoever is picked goes last, so nobody else on the square covers the ring.
  for (const mark of marks.filter((each) => each !== picked).concat(picked ?? [])) {
    const selected = mark === picked;
    // Only people fill their square, so a door or a sign reads as something smaller.
    const inset = mark.kind === "person" ? Math.min(1, box / 4) : box / 4;
    const size = box - 2 * inset;
    const [x, y] = [corner.x + mark.x * box + inset, corner.y + mark.y * box + inset];
    ctx.lineWidth = selected ? 2 : 1;
    ctx.strokeStyle = selected ? lead : "rgba(255, 255, 255, 0.85)";
    ctx.strokeRect(x, y, size, size);
    if (!selected) continue;
    ctx.globalAlpha = 0.22;
    ctx.fillStyle = lead;
    ctx.fillRect(x, y, size, size);
    ctx.globalAlpha = 1;
  }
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
