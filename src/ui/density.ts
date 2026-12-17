export type UiDensity = "comfortable" | "compact";

export const DEFAULT_UI_DENSITY: UiDensity = "comfortable";
export const UI_DENSITY_STORAGE_KEY = "cartridge.ui.density";

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function isStorageLike(value: unknown): value is StorageLike {
  return (
    typeof value === "object" &&
    value !== null &&
    "getItem" in value &&
    typeof value.getItem === "function" &&
    "setItem" in value &&
    typeof value.setItem === "function"
  );
}

function defaultStorage(): StorageLike | null {
  try {
    if (typeof window === "undefined") return null;
    const candidate: unknown = window.localStorage;
    return isStorageLike(candidate) ? candidate : null;
  } catch {
    return null;
  }
}

export function parseUiDensity(raw: unknown): UiDensity {
  return raw === "compact" ? "compact" : DEFAULT_UI_DENSITY;
}

export function toggleUiDensity(current: UiDensity): UiDensity {
  return current === "compact" ? "comfortable" : "compact";
}

export function readUiDensity(storage?: StorageLike | null): UiDensity {
  const store = storage === undefined ? defaultStorage() : storage;
  if (!store) return DEFAULT_UI_DENSITY;
  try {
    return parseUiDensity(store.getItem(UI_DENSITY_STORAGE_KEY));
  } catch {
    return DEFAULT_UI_DENSITY;
  }
}

export function writeUiDensity(density: UiDensity, storage?: StorageLike | null): void {
  const store = storage === undefined ? defaultStorage() : storage;
  if (!store) return;
  try {
    store.setItem(UI_DENSITY_STORAGE_KEY, density);
  } catch {
    // Ignore storage write failures (private mode / quota).
  }
}
