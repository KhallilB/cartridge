import { describe, expect, it, vi } from "vitest";
import { type MapState, createMapStore, mapReducer } from "./mapStore";

const bram = { mapId: "deck", key: "people#1" };
const open: MapState = { mapId: "deck", scale: 2, pick: bram };

describe("mapReducer", () => {
  it("drops the pick when a map opens", () => {
    expect(mapReducer(open, { type: "openMap", mapId: "hold" })).toEqual({
      mapId: "hold",
      scale: 2,
      pick: null,
    });
  });

  it("opens the map of whoever is picked", () => {
    const pick = { mapId: "hold", key: "people#2" };
    expect(mapReducer(open, { type: "pick", pick })).toEqual({ mapId: "hold", scale: 2, pick });
    expect(mapReducer(open, { type: "clearPick" })).toEqual({ ...open, pick: null });
  });

  it("zooms one step at a time and stops at each end", () => {
    const zoom = (scale: number, by: 1 | -1) =>
      mapReducer({ ...open, scale }, { type: "zoom", by }).scale;
    expect([zoom(2, 1), zoom(4, 1), zoom(2, -1), zoom(1, -1)]).toEqual([3, 4, 1, 1]);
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
