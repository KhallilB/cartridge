import { expect, it } from "vitest";
import { SCHEME_IDS, computeSchemePalette, oklchToLinearSrgb } from "../schemes";
import { extractScheme } from "./extractScheme";

it("distinguishes no project from absent or unusable art", () => {
  expect(extractScheme(null)).toBe("smoke");
  for (const data of [
    [],
    [127, 127, 127, 255],
    [255, 0, 0, 255],
    [255, 0, 80, 255],
    [255, 128, 0],
    [0, 255, 0, 0],
  ]) {
    expect(extractScheme(new Uint8ClampedArray(data))).toBe("cobalt");
  }
});

it.each([
  [0, 255, 255, "lagoon"],
  [0, 0, 255, "cobalt"],
  [128, 80, 255, "aurora"],
  [180, 0, 255, "violet"],
  [255, 0, 255, "plum"],
  [255, 150, 0, "amber"],
  [0, 255, 0, "pine"],
] as const)("maps RGB %i %i %i to %s", (r, g, b, id) => {
  expect(extractScheme(new Uint8ClampedArray([r, g, b, 255]))).toBe(id);
});

it("weights visible hue by chroma and ignores danger red", () => {
  const pixels = new Uint8ClampedArray([
    255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 255, 10, 100, 135, 100, 255, 100, 135, 100, 255, 0, 255,
    255, 255,
  ]);
  expect(extractScheme(pixels)).toBe("lagoon");
});

it("keeps every swatch within the 96% chroma cap", () => {
  for (const id of SCHEME_IDS) {
    const { l, c, h } = computeSchemePalette(id).body;
    for (const channel of oklchToLinearSrgb(l, (c - 0.000005) / 0.96, h)) {
      expect(channel).toBeGreaterThanOrEqual(0);
      expect(channel).toBeLessThanOrEqual(1);
    }
  }
});
