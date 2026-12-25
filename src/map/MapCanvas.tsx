import { type KeyboardEvent, type MouseEvent, useEffect, useMemo, useRef } from "react";
import { type Camera, type Rect, toSquare } from "./camera";
import { type MapMark, markKey } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";
import { paintArt, paintMap, watchColour } from "./paint";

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

  const art = useMemo(() => paintArt(image), [image]);
  // The canvas is as large as the map for now, so the camera shows all of it and stays still.
  const clear: Rect = useMemo(() => ({ x: 0, y: 0, w: width, h: height }), [height, width]);
  const camera: Camera = useMemo(
    () => ({ cx: image.widthPx / 2, cy: image.heightPx / 2, zoom: scale }),
    [image, scale],
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const draw = () => paintMap(canvas, { art, marks, picked }, camera, clear, 1);
    draw();
    return watchColour(canvas, draw);
  }, [art, camera, clear, marks, picked]);

  const handleClick = (e: MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    const at = toSquare(
      camera,
      clear,
      ((e.clientX - rect.left) / rect.width) * width,
      ((e.clientY - rect.top) / rect.height) * height,
    );
    onSquare(at.x, at.y);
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
