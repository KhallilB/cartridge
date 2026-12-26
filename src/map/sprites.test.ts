// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MapMark } from "./look";
import { createSprites } from "./sprites";

const MARK: MapMark = {
  kind: "person",
  name: "Person 1",
  x: 1,
  y: 1,
  record: { schema_id: "people", id: "1" },
  picture: { set: "walkers", id: 3, label: "Walker", field: null },
  leads_to: null,
  note: null,
};
const image = { width: 16, height: 16 } as ImageData;

describe("Sprites that were read before", () => {
  beforeEach(() => void vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null));
  afterEach(() => vi.restoreAllMocks());

  it("forgets a picture that a newer version can't read, also while the next one loads", () => {
    const sprites = createSprites();
    sprites.read("walkers", new Map([[3, image]]));
    expect(sprites.of([MARK]).has(MARK)).toBe(true);
    // Nothing of the next version is in yet, so the old one stays.
    sprites.read("walkers", new Map());
    expect(sprites.of([MARK]).has(MARK)).toBe(true);
    sprites.read("walkers", new Map([[3, null]]));
    expect(sprites.of([MARK]).has(MARK)).toBe(false);
    sprites.read("walkers", new Map());
    expect(sprites.of([MARK]).has(MARK)).toBe(false);
  });
});
