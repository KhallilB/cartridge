import { describe, expect, it } from "vitest";
import { floatingChat, hasFillRoom, resolveWidths } from "../shell/layout";
import { type Rect, fitWhole, overlaps } from "./camera";
import { mapLayout } from "./mapLayout";

const SIZES = [380, 560, 639, 640, 860, 1392].flatMap((w) => [240, 500, 900].map((h) => [w, h]));
const isInside = (a: Rect, b: Rect) =>
  a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h;

describe("mapLayout", () => {
  it("puts the editor beside the map from 640 px, and under it below that", () => {
    const beside = mapLayout(640, 700, null, true);
    expect(beside.editor).toEqual({ x: beside.stage.w, y: 0, w: 640 - beside.stage.w, h: 700 });
    expect(beside.stage.h).toBe(700);
    const under = mapLayout(639, 700, null, true);
    expect(under.editor).toEqual({ x: 0, y: under.stage.h, w: 639, h: 700 - under.stage.h });
    expect(under.stage.w).toBe(639);
  });

  it.each(SIZES)("shows the map and the editor whole at %i by %i", (w = 0, h = 0) => {
    const { stage, editor, chat, clear } = mapLayout(w, h, null, true);
    const space = { x: 0, y: 0, w, h };
    expect(isInside(stage, space) && isInside(editor, space)).toBe(true);
    expect(overlaps(stage, editor)).toBe(false);
    // Neither takes so much that the other is no use.
    expect(Math.min(stage.w, editor.w)).toBeGreaterThan(300);
    expect(stage.h).toBeGreaterThanOrEqual(Math.min(h * 0.4, w * 0.7));
    expect(editor.h).toBeGreaterThanOrEqual(h * 0.5);
    expect([chat, clear]).toEqual([null, [stage]]);
  });

  it.each([380, 860])("gives the map all of it without an editor, at %i wide", (w) => {
    const { stage, editor } = mapLayout(w, 700, null, false);
    expect(stage).toEqual({ x: 0, y: 0, w, h: 700 });
    expect(editor.w * editor.h).toBe(0);
  });

  it.each([
    [960, 700, true],
    [1392, 800, true],
    [1392, 800, false],
    [2000, 700, true],
    [1351, 700, true],
    [1150, 700, true],
    [832, 480, true],
  ])("fills a window of %i by %i, clear of what floats on it", (w, h, editorOpen) => {
    const { stage, editor, chat, clear } = mapLayout(w, h, floatingChat(w, h), editorOpen);
    expect(stage).toEqual({ x: 0, y: 0, w, h });
    expect(chat).toMatchObject({ w: w < 1352 ? 320 : 400 });
    expect(editor.w > 0).toBe(editorOpen);
    for (const on of [editor, chat as Rect]) {
      for (const part of clear) expect(overlaps(part, on)).toBe(false);
      expect(isInside(on, stage)).toBe(true);
    }
    for (const part of clear) expect(isInside(part, stage)).toBe(true);
    // Room for whoever is picked, with some map around them.
    expect(Math.max(...clear.map((part) => Math.min(part.w, part.h)))).toBeGreaterThan(200);
    expect(overlaps(editor, chat as Rect)).toBe(false);
  });

  // The widest and narrowest panel, the game open and closed, and the toolbar in one row and two.
  const windows = [
    880, 900, 1000, 1100, 1199, 1200, 1280, 1366, 1401, 1402, 1420, 1440, 1920, 2560,
  ];
  it.each(windows)("keeps these maps as large as in a panel, in a window %i wide", (window) => {
    const wide = window >= 1200;
    const space = window - 48 - 2;
    for (const h of [560, 600, 640, 700, 800, 1000, 1400]) {
      expect(hasFillRoom(space, h, true)).toBe(space >= 832);
      if (space < 832) continue;
      for (const dock of wide ? [420, null] : [null])
        for (const wanted of wide ? [280, 860, 9999] : [478])
          for (const bar of [111, 144]) {
            const panel = wide ? resolveWidths(space, { drawer: wanted, dock }).drawer : 478;
            const float = floatingChat(space, h);
            const [w, high] = [wide ? space : space - 2, h - bar];
            const own = mapLayout(panel, high, null, true);
            const full = mapLayout(w, high, { ...float, y: float.y - bar }, true);
            const zoom = (clear: readonly Rect[], map: Rect) =>
              Math.max(...clear.map((part) => fitWhole(map, part, 8).zoom));
            for (const [across, down] of [
              [10, 100],
              [20, 14],
              [40, 40],
              [60, 30],
              [60, 60],
              [100, 10],
            ]) {
              const map = { x: 0, y: 0, w: (across ?? 0) * 16, h: (down ?? 0) * 16 };
              expect(zoom(full.clear, map)).toBeGreaterThanOrEqual(zoom(own.clear, map));
            }
            // The editor is as high as it was, and the chat has three lines above its message box.
            expect(full.editor.h).toBeGreaterThanOrEqual(own.editor.h - 24);
            expect(float.h).toBeGreaterThanOrEqual(200);
          }
    }
  });

  it("never gives anything a size below nothing", () => {
    for (const chat of [floatingChat(0, 0), null])
      for (const { w, h } of Object.values(mapLayout(0, 0, chat, true)).flatMap((r) => r ?? []))
        expect(Math.min(w, h)).toBeGreaterThanOrEqual(0);
  });
});
