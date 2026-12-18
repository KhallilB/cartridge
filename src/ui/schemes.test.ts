import { describe, expect, it } from "vitest";
import {
  DEFAULT_SCHEME_ID,
  EMPTY_SCHEME_ID,
  SCHEMES,
  SCHEME_IDS,
  computeSchemePalette,
  isForbiddenLeadHue,
  oklchToLinearSrgb,
  parseSchemeId,
  resolveMetalForHue,
  ridgeColor,
  schemeToCssVars,
} from "./schemes";

function relativeLuminance(r: number, g: number, b: number): number {
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

describe("Cartridge OKLCH schemes", () => {
  it("defines all eight canonical schemes with Cobalt house colour and Smoke empty default", () => {
    expect(SCHEME_IDS).toEqual([
      "lagoon",
      "cobalt",
      "aurora",
      "violet",
      "plum",
      "amber",
      "pine",
      "smoke",
    ]);
    expect(DEFAULT_SCHEME_ID).toBe("cobalt");
    expect(EMPTY_SCHEME_ID).toBe("smoke");
    expect(SCHEMES.cobalt.leadHue).toBe(262);
    expect(SCHEMES.cobalt.strength).toBe(1.12);
    expect(SCHEMES.cobalt.depth).toBe(0.46);
    expect(SCHEMES.cobalt.metal).toBe("gold");
    expect(SCHEMES.smoke.ridgeArc).toBeNull();
  });

  it("rejects lead hues inside the forbidden red danger band (350-40 degrees)", () => {
    for (const bad of [350, 355, 359.9, 0, 15, 40, -5, 360]) {
      expect(isForbiddenLeadHue(bad)).toBe(true);
    }
    for (const good of [40.1, 62, 155, 202, 262, 284, 306, 342, 349.9]) {
      expect(isForbiddenLeadHue(good)).toBe(false);
    }
  });

  it("keeps film, body, and deep strictly within sRGB gamut and >= 4.5:1 white contrast on flat body", () => {
    for (const id of SCHEME_IDS) {
      const palette = computeSchemePalette(id);
      for (const token of [palette.film, palette.body, palette.deep]) {
        const [r, g, b] = oklchToLinearSrgb(token.l, token.c, token.h);
        expect(r).toBeGreaterThanOrEqual(-1e-4);
        expect(r).toBeLessThanOrEqual(1 + 1e-4);
        expect(g).toBeGreaterThanOrEqual(-1e-4);
        expect(g).toBeLessThanOrEqual(1 + 1e-4);
        expect(b).toBeGreaterThanOrEqual(-1e-4);
        expect(b).toBeLessThanOrEqual(1 + 1e-4);
      }
      const [br, bg, bb] = oklchToLinearSrgb(palette.body.l, palette.body.c, palette.body.h);
      const bodyLum = relativeLuminance(Math.max(0, br), Math.max(0, bg), Math.max(0, bb));
      const contrastWithWhite = (1 + 0.05) / (bodyLum + 0.05);
      expect(contrastWithWhite).toBeGreaterThanOrEqual(5.5);
    }
  });

  it("warms film 14 degrees toward yellow (90) and cools deep 16 degrees toward blue (275)", () => {
    const cobalt = computeSchemePalette("cobalt");
    // 262 -> 90 shortest arc is -172 deg, so +14 toward 90 moves to 248
    expect(cobalt.film.h).toBeCloseTo(248, 3);
    // 262 -> 275 shortest arc is +13 deg (< 16), clamps at 275
    expect(cobalt.deep.h).toBeCloseTo(275, 3);

    const lagoon = computeSchemePalette("lagoon");
    // 202 -> 90 is -112 deg, so 14 toward 90 is 188
    expect(lagoon.film.h).toBeCloseTo(188, 3);
    // 202 -> 275 is +73 deg, so 16 toward 275 is 218
    expect(lagoon.deep.h).toBeCloseTo(218, 3);
  });

  it("alternates ridge lightness (0.83 / 0.72) along the 12-revision arc", () => {
    const r0 = ridgeColor("cobalt", 0);
    const r1 = ridgeColor("cobalt", 1);
    const r12 = ridgeColor("cobalt", 12);
    expect(r0.l).toBe(0.83);
    expect(r1.l).toBe(0.72);
    expect(r0.h).toBeCloseTo(r12.h, 3);
    expect(r0.h).not.toBeCloseTo(r1.h, 3);

    const smoke0 = ridgeColor("smoke", 0);
    const smoke1 = ridgeColor("smoke", 1);
    expect(smoke0.l).toBe(0.83);
    expect(smoke1.l).toBe(0.72);
    expect(smoke0.h).toBe(SCHEMES.smoke.leadHue);
  });

  it("resolves complementary contact metal and fails closed on unknown scheme ids", () => {
    expect(resolveMetalForHue(262)).toBe("gold");
    expect(resolveMetalForHue(62)).toBe("silver");
    expect(resolveMetalForHue(202)).toBe("copper");
    expect(parseSchemeId("lagoon")).toBe("lagoon");
    expect(parseSchemeId("crimson")).toBe("cobalt");
    expect(parseSchemeId(null)).toBe("cobalt");
  });

  it("emits CSS custom properties for scheme tokens", () => {
    const vars = schemeToCssVars("cobalt");
    expect(vars["--crt-lead-film"]).toMatch(/^oklch\(/);
    expect(vars["--crt-lead-body"]).toMatch(/^oklch\(/);
    expect(vars["--crt-lead-deep"]).toMatch(/^oklch\(/);
    expect(vars["--crt-metal"]).toMatch(/^oklch\(/);
  });
});
