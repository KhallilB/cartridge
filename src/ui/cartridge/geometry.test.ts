import { describe, expect, it } from "vitest";
import { ridgeColor } from "../schemes";
import {
  CARTRIDGE_BOX,
  DOCK_BOX,
  MAX_VISIBLE_RIDGES,
  type RevisionEntry,
  buildCartridgeOutlinePath,
  computeCoreSampleRidges,
  computeDetailVisibility,
} from "./geometry";

describe("Cartridge geometry and detail-follows-size rules", () => {
  it("encodes canonical 192x124 cartridge, 3:2 window, and 246-wide dock proportions", () => {
    expect(CARTRIDGE_BOX.width).toBe(192);
    expect(CARTRIDGE_BOX.height).toBe(124);
    expect(CARTRIDGE_BOX.topLevelWidth).toBe(112);
    expect(CARTRIDGE_BOX.shoulderDeg).toBe(10);
    expect(CARTRIDGE_BOX.footWidth).toBe(144);
    expect(CARTRIDGE_BOX.footHeight).toBe(20);
    expect(CARTRIDGE_BOX.windowWidth).toBe(117);
    expect(CARTRIDGE_BOX.windowHeight).toBe(78);
    expect(CARTRIDGE_BOX.windowWidth / CARTRIDGE_BOX.windowHeight).toBe(1.5);
    expect(DOCK_BOX.width).toBe(246);
    expect(DOCK_BOX.postAboveFoot).toBe(27);
    expect(DOCK_BOX.baseBelowFoot).toBe(31);
    expect(DOCK_BOX.renderWidthPx).toBe(88);
  });

  it("fades traces, fine cuts, and parting line from 200px down to 105px and hides them at 88px", () => {
    const full = computeDetailVisibility(200);
    expect(full.traces).toBe(1);
    expect(full.fineCuts).toBe(1);
    expect(full.partingLine).toBe(1);
    expect(full.dockEdgeStep).toBe(1);

    const mid = computeDetailVisibility(152.5);
    expect(mid.traces).toBeCloseTo(0.5, 4);
    expect(mid.fineCuts).toBeCloseTo(0.5, 4);
    expect(mid.partingLine).toBeCloseTo(0.5, 4);

    const hiddenAt105 = computeDetailVisibility(105);
    expect(hiddenAt105.traces).toBe(0);
    expect(hiddenAt105.fineCuts).toBe(0);
    expect(hiddenAt105.partingLine).toBe(0);

    const dock88 = computeDetailVisibility(88);
    expect(dock88.traces).toBe(0);
    expect(dock88.fineCuts).toBe(0);
    expect(dock88.partingLine).toBe(0);
    expect(dock88.dockEdgeStep).toBe(0);
    expect(dock88.edgeRadiusPx).toBe(2);

    const large = computeDetailVisibility(360);
    expect(large.edgeRadiusPx).toBe(6.5);
  });

  it("builds a symmetric cartridge outline path anchored at 192x124 with 10-degree shoulders and rounded outer corners", () => {
    const path = buildCartridgeOutlinePath();
    expect(path.startsWith("M ")).toBe(true);
    expect(path.endsWith(" Z")).toBe(true);
    // Rounded transitions using CARTRIDGE_BOX.outerRadius (8) via quadratic Q segments
    expect(path).toContain(" Q ");
    expect(path).toContain("40,0");
    expect(path).toContain("152,0");
  });
});

describe("Core-sample ridge calculator", () => {
  it("keeps the last 6 revisions newest-at-top with alternating 0.83/0.72 lightness and provenance cues", () => {
    const revisions: readonly RevisionEntry[] = [
      { id: "r0", index: 0, provenance: "user" },
      { id: "r1", index: 1, provenance: "agent" },
      { id: "r2", index: 2, provenance: "user" },
      { id: "r3", index: 3, provenance: "agent" },
      { id: "r4", index: 4, provenance: "user" },
      { id: "r5", index: 5, provenance: "agent" },
      { id: "r6", index: 6, provenance: "user" },
      { id: "r7", index: 7, provenance: "agent" },
    ];

    const ridges = computeCoreSampleRidges(revisions, "cobalt");
    expect(ridges).toHaveLength(MAX_VISIBLE_RIDGES);
    expect(ridges.map((r) => r.id)).toEqual(["r7", "r6", "r5", "r4", "r3", "r2"]);
    expect(ridges.map((r) => r.slot)).toEqual([0, 1, 2, 3, 4, 5]);
    expect(ridges.map((r) => r.lightness)).toEqual([0.72, 0.83, 0.72, 0.83, 0.72, 0.83]);
    expect(ridges.map((r) => r.pattern)).toEqual([
      "split-light",
      "fine-cuts",
      "split-light",
      "fine-cuts",
      "split-light",
      "fine-cuts",
    ]);
    expect(ridges[0]?.color).toEqual(ridgeColor("cobalt", 7));
    expect(ridges[5]?.color).toEqual(ridgeColor("cobalt", 2));
  });

  it("handles Smoke scheme and empty or negative revision indices safely without NaN", () => {
    expect(computeCoreSampleRidges([], "smoke")).toEqual([]);
    const ridges = computeCoreSampleRidges(
      [
        { id: "bad", index: -3, provenance: "user" },
        { id: "nan", index: Number.NaN, provenance: "agent" },
      ],
      "smoke",
    );
    expect(ridges).toHaveLength(2);
    for (const r of ridges) {
      expect(Number.isFinite(r.color.l)).toBe(true);
      expect(Number.isFinite(r.color.c)).toBe(true);
      expect(Number.isFinite(r.color.h)).toBe(true);
      expect(r.color.c).toBeLessThanOrEqual(0.015);
    }
  });
});
