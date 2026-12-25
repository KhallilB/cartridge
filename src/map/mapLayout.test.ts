import { describe, expect, it } from "vitest";
import { floatingChat } from "../shell/layout";
import { type Rect, overlaps } from "./camera";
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
    expect([chat, clear]).toEqual([null, stage]);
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
    [852, 700, true],
    [684, 700, true],
    [683, 700, true],
    [342, 660, true],
  ])("fills a window of %i by %i, clear of what floats on it", (w, h, editorOpen) => {
    const { stage, editor, chat, clear } = mapLayout(w, h, floatingChat(w, h), editorOpen);
    expect(stage).toEqual({ x: 0, y: 0, w, h });
    expect(chat).toMatchObject({ w: w < 1000 ? Math.min(320, w - 24) : 400 });
    expect(editor.w > 0).toBe(editorOpen);
    expect(isInside(clear, stage)).toBe(true);
    // Room for whoever is picked, with some map around them.
    expect(Math.min(clear.w, clear.h)).toBeGreaterThan(150);
    for (const on of [editor, chat as Rect]) {
      expect(overlaps(clear, on)).toBe(false);
      expect(isInside(on, stage)).toBe(true);
    }
    expect(overlaps(editor, chat as Rect)).toBe(false);
  });

  it("never gives anything a size below nothing", () => {
    for (const chat of [floatingChat(0, 0), null])
      for (const { w, h } of Object.values(mapLayout(0, 0, chat, true)).filter((r) => r !== null))
        expect(Math.min(w, h)).toBeGreaterThanOrEqual(0);
  });
});
