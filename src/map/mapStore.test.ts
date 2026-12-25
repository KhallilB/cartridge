import { describe, expect, it, vi } from "vitest";
import { type MapState, createMapStore, mapReducer } from "./mapStore";

const bram = { mapId: "deck", key: "people#1" };
const camera = { cx: 40, cy: 32, zoom: 2.5 };
const open: MapState = {
  mapId: "deck",
  pick: bram,
  follow: "free",
  camera,
  least: 0.5,
  draft: [],
  discards: 0,
  saved: null,
};
const whole = {
  follow: "whole",
  camera: null,
  least: 0.5,
  draft: [],
  discards: 0,
  saved: null,
};

describe("mapReducer", () => {
  it("drops the pick when a map opens", () => {
    expect(mapReducer(open, { type: "openMap", mapId: "hold" })).toEqual({
      mapId: "hold",
      pick: null,
      ...whole,
    });
    expect(mapReducer(open, { type: "openMap", mapId: "deck" })).toEqual({ ...open, pick: null });
  });

  it("opens the map of whoever is picked", () => {
    const pick = { mapId: "hold", key: "people#2" };
    expect(mapReducer(open, { type: "pick", pick })).toEqual({ mapId: "hold", pick, ...whole });
    expect(mapReducer(open, { type: "clearPick" })).toEqual({ ...open, pick: null });
  });

  it("keeps unsaved changes when another map opens, and forgets them only when told", () => {
    const u8 = (value: number) => ({ kind: "u8", value }) as const;
    const ref = { schema_id: "people", id: "1" };
    const x = { type: "change", ref, field: "x", value: u8(3), base: u8(2) } as const;
    const changed = mapReducer(open, x);
    const draft = [{ schemaId: "people", entityId: "1", fields: { x: u8(3) } }];
    expect(changed.draft).toEqual(draft);
    expect(mapReducer(changed, { type: "openMap", mapId: "hold" }).draft).toBe(changed.draft);
    expect(mapReducer(changed, { type: "clearPick" }).draft).toBe(changed.draft);
    const saved = { key: "people#1", as: 4 };
    const after = mapReducer(changed, { type: "saved", edits: draft, saved });
    expect(after.draft).toEqual([]);
    // Who was saved, and as which version, is still true once another map is open.
    expect(mapReducer(after, { type: "openMap", mapId: "hold" }).saved).toBe(saved);
    expect(mapReducer(changed, { type: "discard" }).draft).toEqual([]);
    // Half-typed text is in no draft, but goes too.
    expect(mapReducer(open, { type: "discard" }).discards).toBe(open.discards + 1);
  });

  it("remembers where the camera rests, but not from a map that is closing", () => {
    const next = { ...camera, zoom: 3 };
    expect(mapReducer(open, { type: "rest", mapId: "deck", camera: next, least: 0.5 }).camera).toBe(
      next,
    );
    expect(mapReducer(open, { type: "rest", mapId: "hold", camera: next, least: 0.5 })).toBe(open);
    expect(
      mapReducer(open, { type: "rest", mapId: "deck", camera: { ...camera }, least: 0.5 }),
    ).toBe(open);
    const smaller = { type: "rest", mapId: "deck", camera, least: 0.2 } as const;
    expect(mapReducer(open, smaller).least).toBe(0.2);
  });
});

describe("createMapStore", () => {
  it("tells whoever is listening, until they stop", () => {
    const store = createMapStore();
    const listener = vi.fn();
    const stop = store.subscribe(listener);
    store.dispatch({ type: "openMap", mapId: "deck" });
    expect(store.getSnapshot().mapId).toBe("deck");
    expect(listener).toHaveBeenCalledTimes(1);
    stop();
    store.dispatch({ type: "pick", pick: bram });
    expect(store.getSnapshot().pick).toEqual(bram);
    expect(listener).toHaveBeenCalledTimes(1);
  });
});
