import { describe, expect, it } from "vitest";
import {
  DEFAULT_UI_DENSITY,
  type StorageLike,
  UI_DENSITY_STORAGE_KEY,
  loadUiDensity,
  parseUiDensity,
  saveUiDensity,
  toggleUiDensity,
} from "./density";

function createMemoryStorage(initial: Record<string, string> = {}): StorageLike & {
  readonly data: Map<string, string>;
} {
  const data = new Map<string, string>(Object.entries(initial));
  return {
    data,
    getItem(key: string): string | null {
      return data.get(key) ?? null;
    },
    setItem(key: string, value: string): void {
      data.set(key, value);
    },
  };
}

describe("ui density preference", () => {
  it("defaults to comfortable when storage is empty or unavailable", () => {
    expect(DEFAULT_UI_DENSITY).toBe("comfortable");
    expect(loadUiDensity(createMemoryStorage())).toBe("comfortable");
    expect(loadUiDensity(null)).toBe("comfortable");
  });

  it("toggles cleanly between comfortable and compact", () => {
    expect(toggleUiDensity("comfortable")).toBe("compact");
    expect(toggleUiDensity("compact")).toBe("comfortable");
  });

  it("round-trips valid persisted density through StorageLike", () => {
    const storage = createMemoryStorage();
    expect(saveUiDensity("compact", storage)).toBe(true);
    expect(storage.data.get(UI_DENSITY_STORAGE_KEY)).toBe("compact");
    expect(loadUiDensity(storage)).toBe("compact");

    expect(saveUiDensity("comfortable", storage)).toBe(true);
    expect(loadUiDensity(storage)).toBe("comfortable");
  });

  it("fails closed to comfortable on corrupted or unknown persisted values", () => {
    expect(parseUiDensity(null)).toBe("comfortable");
    expect(parseUiDensity(undefined)).toBe("comfortable");
    expect(parseUiDensity("ultra-dense")).toBe("comfortable");
    expect(parseUiDensity("COMPACT")).toBe("comfortable");
    expect(parseUiDensity(42)).toBe("comfortable");

    const corrupted = createMemoryStorage({ [UI_DENSITY_STORAGE_KEY]: "invalid-mode" });
    expect(loadUiDensity(corrupted)).toBe("comfortable");
  });

  it("fails closed and returns false when storage throws on read or write", () => {
    const throwingStorage: StorageLike = {
      getItem() {
        throw new Error("storage read denied");
      },
      setItem() {
        throw new Error("quota exceeded");
      },
    };

    expect(loadUiDensity(throwingStorage)).toBe("comfortable");
    expect(saveUiDensity("compact", throwingStorage)).toBe(false);
    expect(saveUiDensity("compact", null)).toBe(false);
  });
});
