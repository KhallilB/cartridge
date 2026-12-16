export const GBA_WIDTH = 240;
export const GBA_HEIGHT = 160;
export const FRAME_RGBA_BYTES = GBA_WIDTH * GBA_HEIGHT * 4;
export const GBA_KEY_A = 1 << 0;

interface TauriInternals {
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>;
}

function getTauriInternals(): TauriInternals | null {
  const w = globalThis as unknown as { __TAURI_INTERNALS__?: TauriInternals };
  return w.__TAURI_INTERNALS__ ?? null;
}

export function isTauriRuntime(): boolean {
  return getTauriInternals() !== null;
}

export async function bootHomebrew(): Promise<number> {
  const tauri = getTauriInternals();
  if (!tauri) {
    throw new Error("Tauri runtime unavailable");
  }
  return tauri.invoke<number>("emulator_boot_homebrew");
}

export async function stepFrameBinary(keys: number): Promise<ArrayBuffer> {
  const tauri = getTauriInternals();
  if (!tauri) {
    throw new Error("Tauri runtime unavailable");
  }
  return tauri.invoke<ArrayBuffer>("emulator_step_frame", { keys });
}

export function paintRgbaFrame(ctx: CanvasRenderingContext2D, buffer: ArrayBuffer): boolean {
  if (buffer.byteLength !== FRAME_RGBA_BYTES) {
    return false;
  }
  const pixels = new Uint8ClampedArray(buffer);
  ctx.putImageData(new ImageData(pixels, GBA_WIDTH, GBA_HEIGHT), 0, 0);
  return true;
}
