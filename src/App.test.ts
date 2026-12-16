import { describe, expect, it, vi } from "vitest";
import { APP_TITLE } from "./App";
import { FRAME_RGBA_BYTES, GBA_HEIGHT, GBA_WIDTH, paintRgbaFrame } from "./emulator";

describe("App", () => {
  it("exports the Cartridge application title", () => {
    expect(APP_TITLE).toBe("Cartridge");
  });

  it("rejects mismatched binary frame lengths before touching canvas", () => {
    const putImageData = vi.fn();
    const ctx = { putImageData } as unknown as CanvasRenderingContext2D;
    expect(paintRgbaFrame(ctx, new ArrayBuffer(16))).toBe(false);
    expect(putImageData).not.toHaveBeenCalled();
    expect(FRAME_RGBA_BYTES).toBe(GBA_WIDTH * GBA_HEIGHT * 4);
  });
});
