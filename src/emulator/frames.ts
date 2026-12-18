import { invoke } from "@tauri-apps/api/core";
import { FRAME_RGBA_BYTES, GBA_HEIGHT, GBA_WIDTH } from "./model";

export type FetchFrame = () => Promise<ArrayBuffer>;

export const fetchTauriFrame: FetchFrame = async () => {
  const raw = await invoke<unknown>("emu_frame");
  if (!(raw instanceof ArrayBuffer))
    throw new Error("The emulator sent a frame that is not binary");
  return raw;
};

export function paintFrame(ctx: CanvasRenderingContext2D, buffer: ArrayBuffer): void {
  if (buffer.byteLength !== FRAME_RGBA_BYTES) {
    throw new Error(`Expected a ${FRAME_RGBA_BYTES}-byte frame, got ${buffer.byteLength} bytes`);
  }
  ctx.putImageData(new ImageData(new Uint8ClampedArray(buffer), GBA_WIDTH, GBA_HEIGHT), 0, 0);
}

/** True for a single flat colour, such as the blank screen before a game draws. */
export function isBlankFrame(buffer: ArrayBuffer): boolean {
  const pixels = new Uint32Array(buffer);
  return pixels.every((pixel) => pixel === pixels[0]);
}
