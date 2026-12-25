import { describe, expect, it, vi } from "vitest";
import { type MapAction, type MapState, createMapStore, mapReducer } from "./mapStore";
import type { Place } from "./place";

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
  place: undefined,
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

describe("Moving someone", () => {
  const u8 = (value: number) => ({ kind: "u8", value }) as const;
  const ref = { schema_id: "people", id: "1" };
  // The names are this game's own, and nobody may stand in its first column.
  const place: Place = {
    rev: 0,
    ref,
    x: { field: "col", base: u8(4), min: 1, max: 9 },
    y: { field: "line", base: u8(3), min: 0, max: 7 },
    locked: false,
  };
  const run = (state: MapState, ...actions: MapAction[]) => actions.reduce(mapReducer, state);
  const ready = run(open, { type: "place", key: bram.key, place });
  const nudge = (dx: number, dy: number): MapAction => ({ type: "nudge", dx, dy });
  const draft = (fields: object) => [{ schemaId: "people", entityId: "1", fields }];

  it("moves a square at a time, stays inside the limits and counts no change for the way back", () => {
    const away = run(ready, nudge(1, 0), nudge(1, 0), nudge(0, 1));
    expect(away.draft).toEqual(draft({ col: u8(6), line: u8(4) }));
    expect(run(away, nudge(-1, 0), nudge(-1, 0), nudge(0, -1)).draft).toEqual([]);
    const edge = run(ready, ...Array<MapAction>(9).fill(nudge(-1, 0)));
    expect(edge.draft).toEqual(draft({ col: u8(1) }));
    expect(run(edge, nudge(-1, 0))).toBe(edge);
  });

  it("moves nobody who is locked, can't be read or isn't picked", () => {
    const locked = run(ready, { type: "place", key: bram.key, place: { ...place, locked: true } });
    const unread = run(ready, { type: "place", key: bram.key, place: null });
    for (const state of [locked, unread, open]) expect(run(state, nudge(1, 0))).toBe(state);
    // Whoever was picked before can still report.
    expect(run(ready, { type: "place", key: "people#2", place: null })).toBe(ready);
    // Shown once they are on screen, they are still the same pick.
    expect(run(ready, { type: "pick", pick: { ...bram } }).place).toBe(place);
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
