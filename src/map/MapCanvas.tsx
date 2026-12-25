import { type KeyboardEvent, type MouseEvent, useEffect, useRef } from "react";
import {
  type DecodedMapImage,
  METATILE_PX,
  type MapEventMarker,
  hitTestMapEvent,
} from "./mapModel";

export interface MapCanvasProps {
  readonly mapId: string;
  readonly image: DecodedMapImage;
  readonly events: readonly MapEventMarker[];
  readonly selectedEventId: string | null;
  readonly scale: number;
  readonly onSelectEvent: (event: MapEventMarker | null) => void;
}
export function MapCanvas({
  mapId,
  image,
  events,
  selectedEventId,
  scale,
  onSelectEvent,
}: MapCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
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
    const [box, size] = [METATILE_PX * scale, Math.max(2, METATILE_PX * scale - 2)];
    const lead = getComputedStyle(canvas).getPropertyValue("--kb-color-ring").trim() || "#3b66f5";
    for (const ev of events) {
      const selected = ev.id === selectedEventId;
      const [x, y] = [ev.x * box + 1, ev.y * box + 1];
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
  }, [events, height, image, scale, selectedEventId, width]);

  const handleClick = (e: MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const x = rect.width > 0 ? (e.clientX - rect.left) * (width / rect.width) : 0;
    const y = rect.height > 0 ? (e.clientY - rect.top) * (height / rect.height) : 0;
    onSelectEvent(hitTestMapEvent(events, x, y, scale));
  };
  const handleKeyDown = (e: KeyboardEvent<HTMLCanvasElement>) => {
    if (e.key === "Escape") {
      // Escape goes back one level: clear the pick first, close the panel next time.
      if (!events.some((ev) => ev.id === selectedEventId)) return;
      e.preventDefault();
      return onSelectEvent(null);
    }
    const delta = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key] ?? 0;
    if (!delta || events.length === 0) return;
    e.preventDefault();
    const idx = events.findIndex((ev) => ev.id === selectedEventId);
    onSelectEvent(events[idx < 0 ? 0 : (idx + delta + events.length) % events.length] ?? null);
  };

  return (
    <canvas
      ref={canvasRef}
      width={width}
      height={height}
      tabIndex={0}
      className="crt-map-canvas"
      aria-label={`Map ${mapId} (${image.widthPx / METATILE_PX}x${image.heightPx / METATILE_PX}, ${events.length} events)`}
      onClick={handleClick}
      onKeyDown={handleKeyDown}
    />
  );
}
