import { describe, expect, it } from "vitest";
import type { EntityRecord } from "../inspector/model";
import {
  MAX_MAP_TILES,
  METATILE_PX,
  decodeMapRgba,
  formatScriptRef,
  hitTestMapEvent,
  loadMapSnapshot,
  parseMapEventRecord,
  parseMapRecord,
} from "./mapModel";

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

function makeEventRecord(overrides?: Partial<EntityRecord["fields"]>): EntityRecord {
  return {
    schema_id: "map_events",
    id: "0:0:0",
    fields: {
      map_id: { kind: "text", value: "0:0" },
      bank: { kind: "u8", value: 0 },
      map_index: { kind: "u8", value: 0 },
      local_id: { kind: "u8", value: 1 },
      graphics_id: { kind: "u8", value: 5 },
      x: { kind: "u16", value: 3 },
      y: { kind: "u16", value: 4 },
      trainer_type: { kind: "u16", value: 1 },
      trainer_range: { kind: "u16", value: 2 },
      script_ptr: { kind: "pointer", value: 0x08100020 },
      script_offset: { kind: "u32", value: 0x00100020 },
      linked_trainer_id: { kind: "text", value: "42" },
      linked_trainer_schema: { kind: "text", value: "trainers" },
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

describe("parseMapEventRecord", () => {
  it("parses valid map_events record with trainer and script links", () => {
    const res = parseMapEventRecord(makeEventRecord());
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value).toMatchObject({
      id: "0:0:0",
      mapId: "0:0",
      localId: 1,
      x: 3,
      y: 4,
      scriptPtr: 0x08100020,
      scriptOffset: 0x00100020,
      linkedTrainerId: "42",
      linkedTrainerSchema: "trainers",
    });
  });

  it("normalizes empty linked trainer strings to null", () => {
    const res = parseMapEventRecord(
      makeEventRecord({
        linked_trainer_id: { kind: "text", value: "" },
        linked_trainer_schema: { kind: "text", value: "" },
      }),
    );
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value.linkedTrainerId).toBeNull();
    expect(res.value.linkedTrainerSchema).toBeNull();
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

describe("hitTestMapEvent", () => {
  const events = [
    {
      id: "0:0:0",
      mapId: "0:0",
      localId: 1,
      graphicsId: 1,
      x: 1,
      y: 2,
      trainerType: 0,
      trainerRange: 0,
      scriptPtr: 0,
      scriptOffset: 0,
      linkedTrainerId: null,
      linkedTrainerSchema: null,
    },
    {
      id: "0:0:1",
      mapId: "0:0",
      localId: 2,
      graphicsId: 2,
      x: 1,
      y: 2,
      trainerType: 1,
      trainerRange: 2,
      scriptPtr: 0x08001000,
      scriptOffset: 0x1000,
      linkedTrainerId: "7",
      linkedTrainerSchema: "trainers",
    },
  ];

  it("returns topmost matching event scaled by zoom, or null outside bounds", () => {
    expect(hitTestMapEvent(events, 16 * 2 + 4, 32 * 2 + 4, 2)?.id).toBe("0:0:1");
    expect(hitTestMapEvent(events, 0, 0, 2)).toBeNull();
  });
});

type Invoke = (name: string, params: Record<string, unknown>) => Promise<unknown>;

describe("loadMapSnapshot", () => {
  it("paginates truncated map_events searches and rejects mismatched map response", async () => {
    const mapRecord = makeMapRecord();
    const invoke = async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_get" && params.schema_id === "maps") {
        return { project_id: "p-1", rev: 2, record: mapRecord };
      }
      if (name === "entity_search" && params.schema_id === "map_events") {
        return params.offset === 0
          ? { items: [{ id: "0:0:0" }], truncated: true, next_offset: 1 }
          : { items: [{ id: "0:0:1" }], truncated: false, next_offset: null };
      }
      if (name === "entity_get_batch" && params.schema_id === "map_events") {
        const ids = params.entity_ids as readonly string[];
        return {
          project_id: "p-1",
          rev: 2,
          records: ids.map((id) => ({ ...makeEventRecord(), id })),
        };
      }
      throw new Error(`unexpected ${name}`);
    };
    const parseGet = (raw: unknown) => {
      const r = raw as { project_id: string; rev: number; record: EntityRecord };
      return { ok: true as const, value: r };
    };
    const parseBatch = (raw: unknown) => {
      const r = raw as { project_id: string; rev: number; records: readonly EntityRecord[] };
      return { ok: true as const, value: r };
    };
    const parseSearch = (raw: unknown) => {
      const r = raw as {
        items: readonly { readonly id: string }[];
        truncated: boolean;
        next_offset: number | null;
      };
      return { ok: true as const, value: r };
    };
    const load = (call: Invoke, mapId: string, loadEvents = true) =>
      loadMapSnapshot(call, parseGet, parseBatch, parseSearch, "p-1", mapId, 2, loadEvents);

    const snap = await load(invoke, "0:0");
    expect(snap.events).toHaveLength(2);

    // A whole game has more events than the page limit, so the search must be for this map only.
    const allIds = [
      ...Array.from({ length: 2500 }, (_, i) => `0:0:${i + 2}`),
      ...["10:3:0", "0:3:0", "0:3:1"],
    ];
    const wholeGame = async (name: string, params: Record<string, unknown>) => {
      if (name !== "entity_search")
        return params.schema_id === "maps"
          ? { project_id: "p-1", rev: 2, record: { ...mapRecord, id: "0:3" } }
          : invoke(name, params);
      const hits = allIds.filter((id) => id.includes(String(params.query ?? "")));
      const end = Number(params.offset) + Number(params.limit);
      const truncated = end < hits.length;
      return {
        items: hits.slice(Number(params.offset), end).map((id) => ({ id })),
        truncated,
        next_offset: truncated ? end : null,
      };
    };
    const late = await load(wholeGame, "0:3");
    expect(late.events.map((e) => e.id)).toEqual(["0:3:0", "0:3:1"]);

    const endless = async (name: string, params: Record<string, unknown>) =>
      name === "entity_search"
        ? { items: [], truncated: true, next_offset: Number(params.offset) + 100 }
        : invoke(name, params);
    await expect(load(endless, "0:0")).rejects.toThrow(/too many events/i);

    const otherRev = async (name: string, params: Record<string, unknown>) => {
      const answer = await invoke(name, params);
      return name === "entity_get_batch" ? { ...answer, rev: 1 } : answer;
    };
    await expect(load(otherRev, "0:0")).rejects.toThrow(/mismatch/i);

    const mismatch = async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_get" && params.schema_id === "maps") {
        return { project_id: "other", rev: 2, record: mapRecord };
      }
      return { items: [], truncated: false, next_offset: null };
    };
    await expect(load(mismatch, "0:0")).rejects.toThrow(/mismatch/i);

    const noEvents = await load(
      async (name, params) => {
        if (name === "entity_search") throw new Error("should not search map_events");
        return invoke(name, params);
      },
      "0:0",
      false,
    );
    expect(noEvents.events).toEqual([]);
  });
});

describe("formatScriptRef", () => {
  it("formats script offset and pointer or reports none", () => {
    expect(formatScriptRef(0x00100020, 0x08100020)).toBe("0x00100020 (0x08100020)");
    expect(formatScriptRef(0, 0)).toBe("None");
    expect(formatScriptRef(0, 0x02000000)).toBe("Not in this game (0x02000000)");
  });
});
