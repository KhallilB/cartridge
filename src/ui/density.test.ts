import { describe, expect, it } from "vitest";
import {
  DEFAULT_UI_DENSITY,
  type StorageLike,
  UI_DENSITY_STORAGE_KEY,
  readUiDensity,
  toggleUiDensity,
  writeUiDensity,
} from "./density";

function makeMemoryStorage(initial: Record<string, string> = {}): StorageLike {
  const map = new Map(Object.entries(initial));
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
  };
}

describe("UI density preference", () => {
  it("defaults to comfortable and toggles cleanly", () => {
    expect(DEFAULT_UI_DENSITY).toBe("comfortable");
    expect(toggleUiDensity("comfortable")).toBe("compact");
    expect(toggleUiDensity("compact")).toBe("comfortable");
  });

  it("round-trips valid persisted density values", () => {
    const storage = makeMemoryStorage();
    expect(readUiDensity(storage)).toBe("comfortable");
    writeUiDensity("compact", storage);
    expect(readUiDensity(storage)).toBe("compact");
  });

  it("fails closed to comfortable on unknown, corrupted, or throwing storage", () => {
    expect(readUiDensity(makeMemoryStorage({ [UI_DENSITY_STORAGE_KEY]: "dense" }))).toBe(
      "comfortable",
    );
    const broken: StorageLike = {
      getItem: () => {
        throw new Error("storage blocked");
      },
      setItem: () => {
        throw new Error("quota exceeded");
      },
    };
    expect(readUiDensity(broken)).toBe("comfortable");
    expect(() => writeUiDensity("compact", broken)).not.toThrow();
  });
});
