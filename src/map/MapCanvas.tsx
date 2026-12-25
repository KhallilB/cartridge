import { type KeyboardEvent, type MouseEvent, useEffect, useRef } from "react";
import { type MapMark, markKey } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";

export interface MapCanvasProps {
  readonly name: string;
  readonly image: DecodedMapImage;
  readonly marks: readonly MapMark[];
  readonly pickedKey: string | null;
  readonly scale: number;
  readonly onPick: (mark: MapMark | null) => void;
  readonly onSquare: (x: number, y: number) => void;
}
export function MapCanvas({
  name,
  image,
  marks,
  pickedKey,
  scale,
  onPick,
  onSquare,
}: MapCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const picked = marks.find((mark) => markKey(mark) === pickedKey);
  const [width, height] = [image.widthPx * scale, image.heightPx * scale];

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.clearRect(0, 0, width, height);
    ctx.imageSmoothingEnabled = false;

    const offscreen = Object.assign(document.createElement("canvas"), {
      width: image.widthPx,
      height: image.heightPx,
    });
    const offCtx = offscreen.getContext("2d");
    if (offCtx && typeof ImageData !== "undefined") {
      offCtx.putImageData(
        new ImageData(new Uint8ClampedArray(image.pixels), image.widthPx, image.heightPx),
        0,
        0,
      );
      ctx.drawImage(offscreen, 0, 0, width, height);
    }
    const box = METATILE_PX * scale;
    const lead = getComputedStyle(canvas).color;
    // Whoever is picked goes last, so nobody else on the square covers the ring.
    for (const mark of marks.filter((each) => each !== picked).concat(picked ?? [])) {
      const selected = mark === picked;
      // Only people fill their square, so a door or a sign reads as something smaller.
      const inset = mark.kind === "person" ? 1 : box / 4;
      const [x, y, size] = [mark.x * box + inset, mark.y * box + inset, box - 2 * inset];
      ctx.lineWidth = selected ? 2 : 1;
      ctx.strokeStyle = selected ? lead : "rgba(255, 255, 255, 0.85)";
      ctx.strokeRect(x, y, size, size);
      if (selected) {
        ctx.save();
        ctx.globalAlpha = 0.22;
        ctx.fillStyle = lead;
        ctx.fillRect(x, y, size, size);
        ctx.restore();
      }
    }
  }, [height, image, marks, picked, scale, width]);

  const handleClick = (e: MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    const [across, down] = [image.widthPx / METATILE_PX, image.heightPx / METATILE_PX];
    onSquare(
      Math.floor(((e.clientX - rect.left) / rect.width) * across),
      Math.floor(((e.clientY - rect.top) / rect.height) * down),
    );
  };
  const handleKeyDown = (e: KeyboardEvent<HTMLCanvasElement>) => {
    if (e.key === "Escape") {
      // Escape goes back one level: clear the pick first, close the panel next time.
      if (!picked) return;
      e.preventDefault();
      return onPick(null);
    }
    const delta = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key] ?? 0;
    if (!delta || marks.length === 0) return;
    e.preventDefault();
    const idx = marks.findIndex((mark) => mark === picked);
    onPick(marks[idx < 0 ? 0 : (idx + delta + marks.length) % marks.length] ?? null);
  };

  return (
    <canvas
      ref={canvasRef}
      width={width}
      height={height}
      tabIndex={0}
      className="crt-map-canvas"
      aria-label={`Map of ${name}, ${image.widthPx / METATILE_PX} by ${image.heightPx / METATILE_PX} squares`}
      onClick={handleClick}
      onKeyDown={handleKeyDown}
    />
  );
}
