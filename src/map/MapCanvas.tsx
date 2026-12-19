import { type MouseEvent, useEffect, useRef } from "react";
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
  const width = image.widthPx * scale;
  const height = image.heightPx * scale;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.clearRect(0, 0, width, height);
    ctx.imageSmoothingEnabled = false;

    const offscreen = document.createElement("canvas");
    offscreen.width = image.widthPx;
    offscreen.height = image.heightPx;
    const offCtx = offscreen.getContext("2d");
    if (offCtx && typeof ImageData !== "undefined") {
      const copy = new Uint8ClampedArray(image.pixels);
      offCtx.putImageData(new ImageData(copy, image.widthPx, image.heightPx), 0, 0);
      ctx.drawImage(offscreen, 0, 0, width, height);
    }

    const box = METATILE_PX * scale;
    const lead = getComputedStyle(canvas).getPropertyValue("--kb-color-ring").trim() || "#3b66f5";
    for (const ev of events) {
      const selected = ev.id === selectedEventId;
      const x = ev.x * box;
      const y = ev.y * box;
      ctx.lineWidth = selected ? 2 : 1;
      ctx.strokeStyle = selected ? lead : "rgba(255, 255, 255, 0.85)";
      ctx.strokeRect(x + 1, y + 1, Math.max(2, box - 2), Math.max(2, box - 2));
      if (selected) {
        ctx.save();
        ctx.globalAlpha = 0.22;
        ctx.fillStyle = lead;
        ctx.fillRect(x + 1, y + 1, Math.max(2, box - 2), Math.max(2, box - 2));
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

  return (
    <canvas
      ref={canvasRef}
      width={width}
      height={height}
      tabIndex={0}
      className="crt-map-canvas"
      aria-label={`Map ${mapId} (${image.widthPx / METATILE_PX}x${image.heightPx / METATILE_PX}, ${events.length} events)`}
      onClick={handleClick}
      onKeyDown={(e) => {
        if (e.key === "Escape") onSelectEvent(null);
      }}
    />
  );
}
