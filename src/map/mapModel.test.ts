import { describe, expect, it } from "vitest";
import type { EntityRecord } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { MAX_MAP_TILES, METATILE_PX, decodeMapRgba, parseMapRecord, readMapArt } from "./mapModel";

function makeSolidTile4bpp(colorIdx: number): number[] {
  const b = ((colorIdx & 0xf) << 4) | (colorIdx & 0xf);
  return new Array<number>(32).fill(b);
}

function makeAsymmetricTile4bpp(tl: number, tr: number, bl: number, br: number): number[] {
  const out = new Array<number>(32).fill(0);
  const setPx = (x: number, y: number, c: number) => {
    const idx = y * 4 + (x >> 1);
    const shift = (x & 1) === 0 ? 0 : 4;
    out[idx] = ((out[idx] ?? 0) & ~(0xf << shift)) | ((c & 0xf) << shift);
  };
  for (let y = 0; y < 4; y++) {
    for (let x = 0; x < 4; x++) {
      setPx(x, y, tl);
      setPx(x + 4, y, tr);
      setPx(x, y + 4, bl);
      setPx(x + 4, y + 4, br);
    }
  }
  return out;
}

function u16le(val: number): [number, number] {
  return [val & 0xff, (val >> 8) & 0xff];
}

function makeMetatile(bottom: number[], top: number[]): number[] {
  return [...bottom.flatMap(u16le), ...top.flatMap(u16le)];
}

function makePalette(entries: Array<[number, number, number, number]>): number[] {
  const pal = new Array<number>(64).fill(0);
  entries.forEach(([r, g, b, a], idx) => {
    const base = idx * 4;
    pal[base] = r;
    pal[base + 1] = g;
    pal[base + 2] = b;
    pal[base + 3] = a;
  });
  return pal;
}

function makeMapRecord(overrides?: Partial<EntityRecord["fields"]>): EntityRecord {
  const primaryTiles = [
    ...makeSolidTile4bpp(0),
    ...makeSolidTile4bpp(1),
    ...makeAsymmetricTile4bpp(2, 3, 0, 0),
  ];
  const primaryMetatiles = makeMetatile([1, 1, 1, 1], [0, 0, 0, 0]);
  const palettesRgba = makePalette([
    [0, 0, 0, 0],
    [10, 20, 30, 255],
    [200, 10, 20, 255],
    [20, 200, 10, 255],
  ]);
  return {
    schema_id: "maps",
    id: "0:0",
    fields: {
      bank: { kind: "u8", value: 0 },
      map_index: { kind: "u8", value: 0 },
      width: { kind: "u32", value: 1 },
      height: { kind: "u32", value: 1 },
      metatile_grid: { kind: "bytes", value: u16le(0) },
      primary_tiles: { kind: "bytes", value: primaryTiles },
      secondary_tiles: { kind: "bytes", value: [] },
      primary_metatiles: { kind: "bytes", value: primaryMetatiles },
      secondary_metatiles: { kind: "bytes", value: [] },
      palettes_rgba: { kind: "bytes", value: palettesRgba },
      object_event_count: { kind: "u8", value: 1 },
      ...overrides,
    },
  };
}

describe("parseMapRecord", () => {
  it("parses valid maps EntityRecord into DecodedMap", () => {
    const res = parseMapRecord(makeMapRecord());
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value.id).toBe("0:0");
    expect(res.value.width).toBe(1);
    expect(res.value.height).toBe(1);
    expect(res.value.objectEventCount).toBe(1);
  });

  it("fails closed on missing fields or invalid dimensions", () => {
    expect(parseMapRecord(makeMapRecord({ width: { kind: "u32", value: 0 } })).ok).toBe(false);
    expect(
      parseMapRecord(
        makeMapRecord({
          width: { kind: "u32", value: 300 },
          height: { kind: "u32", value: 300 },
        }),
      ).ok,
    ).toBe(false);
    expect(MAX_MAP_TILES).toBe(65_536);
    expect(
      parseMapRecord({
        schema_id: "maps",
        id: "0:0",
        fields: {},
      }).ok,
    ).toBe(false);
    expect(parseMapRecord({ ...makeMapRecord(), schema_id: "other" }).ok).toBe(false);
  });
});

describe("decodeMapRgba", () => {
  it("decodes bottom layer pixels and overlays top layer with hFlip/vFlip and transparency", () => {
    const record = makeMapRecord({
      primary_metatiles: {
        kind: "bytes",
        // Tile 2 has TL=red (2), TR=green (3), BL=transparent (0), BR=transparent (0)
        // With hFlip (bit 10 = 0x0400) in top-left 8x8 quadrant, TL becomes green, TR becomes red.
        value: makeMetatile([1, 1, 1, 1], [2 | 0x0400, 0, 0, 0]),
      },
    });
    const parsed = parseMapRecord(record);
    expect(parsed.ok).toBe(true);
    if (!parsed.ok) return;

    const rgba = decodeMapRgba(parsed.value);
    expect(rgba.ok).toBe(true);
    if (!rgba.ok) return;
    expect(rgba.value.widthPx).toBe(METATILE_PX);
    expect(rgba.value.heightPx).toBe(METATILE_PX);

    const px = (x: number, y: number) => {
      const i = (y * METATILE_PX + x) * 4;
      return Array.from(rgba.value.pixels.slice(i, i + 4));
    };
    // Top-left pixel (0,0) gets hFlipped tile 2's TR color -> green (20,200,10,255)
    expect(px(0, 0)).toEqual([20, 200, 10, 255]);
    // (6,0) gets hFlipped tile 2's TL color -> red (200,10,20,255)
    expect(px(6, 0)).toEqual([200, 10, 20, 255]);
    // (0,6) has top layer index 0 (transparent), so bottom layer tile 1 shows through
    expect(px(0, 6)).toEqual([10, 20, 30, 255]);
  });

  it("derives primary/secondary tile and metatile splits from buffer sizes", () => {
    // 1 primary metatile (16B) and 2 primary tiles (64B) — non-512 profile layout.
    const record = makeMapRecord({
      metatile_grid: { kind: "bytes", value: u16le(1) },
      primary_tiles: { kind: "bytes", value: [...makeSolidTile4bpp(0), ...makeSolidTile4bpp(1)] },
      secondary_tiles: { kind: "bytes", value: makeSolidTile4bpp(2) },
      primary_metatiles: { kind: "bytes", value: makeMetatile([1, 1, 1, 1], [0, 0, 0, 0]) },
      secondary_metatiles: { kind: "bytes", value: makeMetatile([2, 2, 2, 2], [0, 0, 0, 0]) },
    });
    const parsed = parseMapRecord(record);
    expect(parsed.ok).toBe(true);
    if (!parsed.ok) return;

    const rgba = decodeMapRgba(parsed.value);
    expect(rgba.ok).toBe(true);
    if (!rgba.ok) return;
    // Pixel (0,0) comes from secondary metatile #0 -> secondary tile #0 (color 2 = red 200,10,20,255)
    expect(Array.from(rgba.value.pixels.slice(0, 4))).toEqual([200, 10, 20, 255]);
  });

  it("fails closed when metatile grid is truncated", () => {
    const parsed = parseMapRecord(makeMapRecord({ metatile_grid: { kind: "bytes", value: [0] } }));
    expect(parsed.ok).toBe(true);
    if (!parsed.ok) return;
    expect(decodeMapRgba(parsed.value).ok).toBe(false);
  });
});

describe("readMapArt", () => {
  const read = (change: object = {}) => {
    const reply = { project_id: "p-1", rev: 2, record: makeMapRecord(), names: {}, limits: {} };
    const invokeCommand = async () => ({ ...reply, ...change });
    return readMapArt({ invokeCommand } as unknown as StudioClient, "p-1", "0:0", 2);
  };

  it("draws the map that was asked for, and refuses any other", async () => {
    expect((await read()).widthPx).toBe(METATILE_PX);
    await expect(read({ project_id: "other" })).rejects.toThrow("a different map");
    await expect(read({ rev: 1 })).rejects.toThrow("a different map");
    await expect(read({ record: { ...makeMapRecord(), id: "0:1" } })).rejects.toThrow(
      "a different map",
    );
  });
});
