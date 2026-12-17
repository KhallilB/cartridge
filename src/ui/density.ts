export type UiDensity = "comfortable" | "compact";

export const DEFAULT_UI_DENSITY: UiDensity = "comfortable";
export const UI_DENSITY_STORAGE_KEY = "cartridge.ui.density";

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export function parseUiDensity(value: unknown): UiDensity {
  return value === "compact" ? "compact" : DEFAULT_UI_DENSITY;
}

export function toggleUiDensity(current: UiDensity): UiDensity {
  return current === "comfortable" ? "compact" : "comfortable";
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

function getDefaultStorage(): StorageLike | null {
  if (typeof window === "undefined") return null;
  try {
    return isStorageLike(window.localStorage) ? window.localStorage : null;
  } catch {
    return null;
  }
}

export function loadUiDensity(storage?: StorageLike | null): UiDensity {
  const target = storage === undefined ? getDefaultStorage() : storage;
  if (!target) return DEFAULT_UI_DENSITY;
  try {
    return parseUiDensity(target.getItem(UI_DENSITY_STORAGE_KEY));
  } catch {
    return DEFAULT_UI_DENSITY;
  }
}

export function saveUiDensity(density: UiDensity, storage?: StorageLike | null): boolean {
  const target = storage === undefined ? getDefaultStorage() : storage;
  if (!target) return false;
  try {
    target.setItem(UI_DENSITY_STORAGE_KEY, density);
    return true;
  } catch {
    return false;
  }
}
