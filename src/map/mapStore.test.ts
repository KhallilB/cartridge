import { describe, expect, it, vi } from "vitest";
import {
  type MapAction,
  type MapState,
  createMapStore,
  escapeStep,
  mapBusy,
  mapReducer,
} from "./mapStore";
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
  madeFor: null,
  setAside: [],
  discards: 0,
  saved: null,
  place: undefined,
  drag: null,
  showing: "after",
  lit: [],
  pointed: false,
  full: false,
  agentRecord: {
    schemaId: "enemies",
    entityId: "2",
    summary: "",
    seq: 3,
  } as MapState["agentRecord"],
  agentLook: { mapId: "deck", key: "people#2", square: null, seq: 4 },
  agentPaused: true,
  agentDue: true,
  agentAway: true,
  review: null,
  pointing: false,
  unpointableReason: null,
  askSeq: 0,
  shows: null,
  over: true,
  near: true,
  carried: false,
};
const whole = {
  follow: "whole",
  camera: null,
  least: 0.5,
  draft: [],
  madeFor: null,
  setAside: [],
  discards: 0,
  saved: null,
  carried: false,
  drag: null,
  full: false,
  showing: "after",
  lit: [],
  pointed: false,
  // Where the agent is and that you paused it outlast the map. The rest was about that map.
  agentLook: open.agentLook,
  agentRecord: open.agentRecord,
  agentPaused: true,
  agentDue: false,
  agentAway: false,
  review: null,
  pointing: false,
  unpointableReason: null,
  askSeq: 0,
  shows: null,
  over: false,
  near: true,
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

  it("shows After again once anything is changed, and for whoever is picked next", () => {
    const u8 = (value: number) => ({ kind: "u8", value }) as const;
    const ref = { schema_id: "people", id: "1" };
    const half = (field: string, base: number) => ({ field, base: u8(base), min: 0, max: 9 });
    const place = { rev: 1, ref, x: half("x", 2), y: half("y", 4), locked: false };
    const now = [
      { type: "place", key: bram.key, place } as const,
      { type: "show", showing: "now" } as const,
    ].reduce(mapReducer, open);
    expect(now.showing).toBe("now");
    const showing = (...actions: MapAction[]) => actions.reduce(mapReducer, now).showing;
    const start = { type: "dragStart", key: bram.key, from: { x: 2, y: 4 } } as const;
    const away = { type: "dragTo", to: { x: 5, y: 5 } } as const;
    const value = { type: "change", ref, field: "sight", value: u8(3), base: u8(4) } as const;
    for (const actions of [
      [{ type: "nudge", dx: 1, dy: 0 }],
      [value],
      [start, away, { type: "dragEnd" }],
      [{ type: "discard" }],
      [{ type: "saved", edits: [], saved: { key: bram.key, as: 2 } }],
      [{ type: "clearPick" }],
      [{ type: "pick", pick: { mapId: "deck", key: "people#2" } }],
      [{ type: "openMap", mapId: "hold" }],
    ] satisfies MapAction[][])
      expect([actions.at(-1)?.type, showing(...actions)]).toEqual([actions.at(-1)?.type, "after"]);
    // None of these changes anything.
    for (const actions of [
      [start, away, { type: "dragCancel" }],
      [start, { type: "dragEnd" }],
      [{ type: "follow", follow: "whole" }],
      [{ type: "pick", pick: bram }],
    ] satisfies MapAction[][])
      expect(showing(...actions)).toBe("now");
  });

  it("keeps the agent's look apart from the pick, and only the latest", () => {
    const look = { mapId: "deck", key: "people#3", square: null, seq: 5 };
    const now = mapReducer(open, { type: "agentLook", look });
    expect([now.agentLook, now.pick]).toEqual([look, bram]);
    expect(mapReducer(now, { type: "agentLook", look: { ...look, seq: 4 } })).toBe(now);
    const due = mapReducer(now, { type: "goToAgent" });
    expect([due.agentDue, due.agentPaused, due.pick, due.mapId]).toEqual([
      true,
      false,
      bram,
      "deck",
    ]);
    // Moving the map by hand calls it off.
    expect(mapReducer(due, { type: "pauseAgent" })).toMatchObject({
      agentPaused: true,
      agentDue: false,
    });
    const change: MapState = { ...due, follow: "change" };
    expect(mapReducer(change, { type: "goToAgent" }).follow).toBe("change");
    expect(mapReducer(change, { type: "goToAgent", isAsked: true }).follow).toBe("free");
  });

  it("is busy with unsaved changes and during a drag, not with a pick alone", () => {
    const x = { kind: "u8", value: 3 } as const;
    const draft = [{ schemaId: "people", entityId: "1", fields: { x } }];
    const drag = { key: bram.key, from: { x: 1, y: 1 }, to: { x: 1, y: 1 } };
    const busy = [open, { ...open, draft }, { ...open, drag }].map(mapBusy);
    expect(busy).toEqual([false, true, true]);
  });

  it("tells what is pointed at only when that changes", () => {
    const [sight, same, none] = [["sight"], ["sight"], []].map(
      (lit) => ({ type: "light", lit }) as MapAction,
    );
    if (!sight || !same || !none) throw new Error("no actions");
    const lit = mapReducer(open, sight);
    expect(lit.lit).toEqual(["sight"]);
    expect(mapReducer(lit, same)).toBe(lit);
    expect(mapReducer(lit, none).lit).toEqual([]);
    expect(mapReducer(open, none)).toBe(open);
    const pointed = mapReducer(open, { type: "pointAt", on: true });
    expect(pointed.pointed).toBe(true);
    expect(mapReducer(pointed, { type: "pointAt", on: true })).toBe(pointed);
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

  it("follows a change only while someone is picked, and never into another map", () => {
    const pick = { mapId: "deck", key: "people#1" };
    const picked = mapReducer(open, { type: "pick", pick });
    const follow = { type: "follow", follow: "change" } as const;
    expect(mapReducer(mapReducer(open, { type: "clearPick" }), follow).follow).toBe("free");
    const on = mapReducer(picked, follow);
    expect(on.follow).toBe("change");
    expect(mapReducer(on, { type: "pick", pick: { ...pick, key: "people#2" } }).follow).toBe(
      "change",
    );
    expect(mapReducer(on, { type: "pick", pick: { mapId: "hold", key: "people#3" } }).follow).toBe(
      "whole",
    );
    expect(mapReducer(on, { type: "openMap", mapId: "hold" }).follow).toBe("whole");
    expect(mapReducer(on, { type: "clearPick" }).follow).toBe("free");
    // A change that needs the whole of a large map is still followed.
    const far = { type: "rest", mapId: "deck", camera: { ...camera, zoom: 0.2 }, least: 0.2 };
    const whole = mapReducer(on, far as Parameters<typeof mapReducer>[1]);
    expect(whole.follow).toBe("change");
    expect(mapReducer(whole, { type: "clearPick" }).follow).toBe("whole");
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
  const start: MapAction = { type: "dragStart", key: bram.key, from: { x: 4, y: 3 } };
  const nudge = (dx: number, dy: number): MapAction => ({ type: "nudge", dx, dy });
  const to = (x: number, y: number): MapAction => ({ type: "dragTo", to: { x, y } });
  const draft = (fields: object) => [{ schemaId: "people", entityId: "1", fields }];

  it("moves a square at a time, stays inside the limits and counts no change for the way back", () => {
    const away = run(ready, nudge(1, 0), nudge(1, 0), nudge(0, 1));
    expect(away.draft).toEqual(draft({ col: u8(6), line: u8(4) }));
    expect(run(away, nudge(-1, 0), nudge(-1, 0), nudge(0, -1)).draft).toEqual([]);
    const edge = run(ready, ...Array<MapAction>(9).fill(nudge(-1, 0)));
    expect(edge.draft).toEqual(draft({ col: u8(1) }));
    expect(run(edge, nudge(-1, 0))).toBe(edge);
  });

  it("changes nothing until the drag ends, and then only what moved", () => {
    const during = run(ready, start, to(6, 3));
    const [from, there] = [
      { x: 4, y: 3 },
      { x: 6, y: 3 },
    ];
    expect(during.drag).toEqual({ key: bram.key, from, to: there, away: true });
    expect(during.draft).toBe(ready.draft);
    const after = run(during, { type: "dragEnd" });
    expect([after.drag, after.draft]).toEqual([null, draft({ col: u8(6) })]);
    // The same square again is nothing to draw.
    expect(run(during, to(6, 3))).toBe(during);
  });

  it("counts from where they are seen, also on Now", () => {
    const show = (showing: "now" | "after"): MapAction => ({ type: "show", showing });
    const end: MapAction = { type: "dragEnd" };
    const now = run(ready, ...Array<MapAction>(5).fill(nudge(1, 0)), nudge(0, 1), show("now"));
    expect(now.draft).toEqual(draft({ col: u8(9), line: u8(4) }));
    const result = (...actions: MapAction[]) => {
      const { draft, showing } = run(now, ...actions);
      return [draft, showing];
    };
    expect(result(nudge(1, 0))).toEqual([draft({ col: u8(5) }), "after"]);
    expect(result(start, to(6, 3), end)).toEqual([draft({ col: u8(6) }), "after"]);
    // Dropped back where they are seen, they are there.
    expect(result(start, to(6, 3), to(4, 3), end)).toEqual([[], "after"]);
    // Neither a cancelled drag nor one that never left the square changes anything.
    for (const actions of [
      [start, to(6, 3), to(4, 3), { type: "dragCancel" } as const],
      [start, to(4, 3), end],
    ])
      expect(result(...actions)).toEqual([now.draft, "now"]);
    expect(result(show("after"), nudge(-1, 0))).toEqual([
      draft({ col: u8(8), line: u8(4) }),
      "after",
    ]);
  });

  it("changes nothing with a key that goes past the edge of the map, also on Now", () => {
    const edge = { ...place, x: { ...place.x, base: u8(1) } };
    const now = run(open, { type: "place", key: bram.key, place: edge }, nudge(1, 0), nudge(1, 0), {
      type: "show",
      showing: "now",
    });
    expect(now.draft).toEqual(draft({ col: u8(3) }));
    expect(run(now, nudge(-1, 0))).toBe(now);
  });

  it("stays inside the limits, by hand and by key", () => {
    expect(run(ready, start, to(-5, 90)).drag?.to).toEqual({ x: 1, y: 7 });
    const nudged = run(ready, ...Array<MapAction>(9).fill({ type: "nudge", dx: -1, dy: 0 }));
    expect(nudged.draft).toEqual(draft({ col: u8(1) }));
    expect(run(nudged, { type: "nudge", dx: -1, dy: 0 })).toBe(nudged);
  });

  it("counts no change for someone who moved back", () => {
    const away = run(ready, start, to(6, 5), { type: "dragEnd" });
    expect(away.draft).toEqual(draft({ col: u8(6), line: u8(5) }));
    const back = { type: "dragStart", key: bram.key, from: { x: 6, y: 5 } } as const;
    expect(run(away, back, to(4, 5), { type: "dragEnd" }).draft).toEqual(draft({ line: u8(5) }));
    expect(run(away, back, to(4, 3), { type: "dragEnd" }).draft).toEqual([]);
  });

  it("keeps a drop until it is known which values it takes", () => {
    const early = run(open, start, to(0, 5), { type: "dragEnd" });
    expect([early.drag?.dropped, early.draft]).toEqual([true, []]);
    expect(run(early, to(8, 8))).toBe(early);
    const known = run(early, { type: "place", key: bram.key, place });
    expect([known.drag, known.draft]).toEqual([null, draft({ col: u8(1), line: u8(5) })]);
    const never = run(early, { type: "place", key: bram.key, place: null });
    expect([never.drag, never.draft]).toEqual([null, []]);
  });

  it.each<[string, MapAction]>([
    ["it is cancelled", { type: "dragCancel" }],
    [
      "a save or a new version locks them",
      { type: "place", key: bram.key, place: { ...place, locked: true } },
    ],
    ["they are gone", { type: "place", key: bram.key, place: null }],
    ["the pick is cleared", { type: "clearPick" }],
    ["another map opens", { type: "openMap", mapId: "hold" }],
    ["someone else is picked", { type: "pick", pick: { mapId: "deck", key: "people#2" } }],
  ])("leaves the changes as they were when %s", (_when, action) => {
    const changed = run(ready, { type: "nudge", dx: 1, dy: 0 });
    const from = { type: "dragStart", key: bram.key, from: { x: 5, y: 3 } } as const;
    const after = run(changed, from, to(8, 6), action, to(9, 6), { type: "dragEnd" });
    expect([after.drag, after.draft]).toEqual([null, changed.draft]);
  });

  it("ends a drag with Discard, and takes no key during one", () => {
    const during = run(
      ready,
      nudge(0, 1),
      { ...start, from: { x: 4, y: 4 } } as MapAction,
      to(6, 4),
    );
    expect(run(during, nudge(1, 0))).toBe(during);
    const after = run(during, { type: "discard" }, { type: "dragEnd" });
    expect([after.drag, after.draft]).toEqual([null, []]);
  });

  it("moves nobody who is locked, can't be read or isn't picked", () => {
    const locked = run(ready, { type: "place", key: bram.key, place: { ...place, locked: true } });
    const unread = run(ready, { type: "place", key: bram.key, place: null });
    for (const state of [locked, unread, open]) {
      expect(run(state, { type: "nudge", dx: 1, dy: 0 })).toBe(state);
      if (state !== open) expect(run(state, start)).toBe(state);
    }
    expect(run(ready, { ...start, key: "people#2" })).toBe(ready);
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

describe("pointing", () => {
  const drag = { key: bram.key, from: { x: 1, y: 1 }, to: { x: 2, y: 1 } };
  const start = { type: "startPointing" } as const;

  it("goes on in another map, and holds off the agent", () => {
    const now = mapReducer(open, start);
    expect([now.pointing, now.pick, now.agentDue, mapBusy(now)]).toEqual([true, bram, false, true]);
    expect(mapReducer(now, { type: "openMap", mapId: "hold" }).pointing).toBe(true);
    expect(mapReducer(now, start)).toBe(now);
    const after = mapReducer(now, { type: "stopPointing" });
    expect([after.pointing, mapBusy(after)]).toEqual([false, false]);
    expect(mapReducer(after, { type: "stopPointing" })).toBe(after);
  });

  it("puts back who is dragged, but not who was dropped and is still being read", () => {
    expect(mapReducer({ ...open, drag }, start).drag).toBeNull();
    const dropped = { ...drag, dropped: true };
    expect(mapReducer({ ...open, drag: dropped }, start).drag).toBe(dropped);
  });

  it("ends with Escape after a drag, and before a review, the full window and the pick", () => {
    const steps = [];
    let now: MapState = { ...open, drag, pointing: true, full: true, review: { proposalId: "a" } };
    for (let step = escapeStep(now); step; step = escapeStep(now)) {
      steps.push(step.type);
      now = mapReducer(now, step);
    }
    expect(steps).toEqual(["dragCancel", "stopPointing", "closeReview", "fill", "clearPick"]);
  });

  it("exits pointing and blocks startPointing while the open map is unpointable", () => {
    const on = mapReducer(open, start);
    expect(on.pointing).toBe(true);
    const reason = "What is on this map can't be read";
    const off = mapReducer(on, { type: "setUnpointable", reason });
    expect([off.pointing, off.unpointableReason, mapBusy(off)]).toEqual([false, reason, false]);
    expect(mapReducer(off, { type: "setUnpointable", reason })).toBe(off);
    expect(mapReducer(off, start)).toBe(off);
    // Opening another map clears unpointableReason and keeps pointing off.
    const nextMap = mapReducer(off, { type: "openMap", mapId: "hold" });
    expect([nextMap.pointing, nextMap.unpointableReason]).toEqual([false, null]);
    // Clearing unpointableReason allows startPointing again.
    const ready = mapReducer(off, { type: "setUnpointable", reason: null });
    expect([ready.pointing, ready.unpointableReason]).toEqual([false, null]);
    expect(mapReducer(ready, start).pointing).toBe(true);
  });
});

describe("full window", () => {
  const state = { ...open, full: true };

  it("stays full as a door leads to another map, and as someone is picked", () => {
    expect(mapReducer(state, { type: "openMap", mapId: "hold" }).full).toBe(true);
    const pick = { mapId: "hold", key: "people#9" };
    expect(mapReducer(state, { type: "pick", pick }).full).toBe(true);
  });

  it("needs a map to fill the window with", () => {
    const none = mapReducer(state, { type: "openMap", mapId: null });
    expect(none.full).toBe(false);
    expect(mapReducer(none, { type: "fill", full: true })).toBe(none);
    expect(mapReducer(state, { type: "fill", full: true })).toBe(state);
  });

  it("is left with Escape after a drag, and before the pick", () => {
    const drag = { key: "people#1", from: { x: 1, y: 1 }, to: { x: 2, y: 1 } };
    const steps = [];
    let now: MapState = { ...state, drag };
    for (let step = escapeStep(now); step; step = escapeStep(now)) {
      steps.push(step.type);
      now = mapReducer(now, step);
    }
    expect(steps).toEqual(["dragCancel", "fill", "clearPick"]);
    expect([now.drag, now.full, now.pick]).toEqual([null, false, null]);
  });
});

describe("a review", () => {
  const start = () => {
    const store = createMapStore();
    store.dispatch({ type: "openMap", mapId: "deck" });
    store.dispatch({ type: "pick", pick: { mapId: "deck", key: "people#1" } });
    const ref = { schema_id: "people", id: "1" };
    const value = { kind: "u8", value: 4 } as const;
    store.dispatch({ type: "change", ref, field: "x", value, base: undefined });
    return store;
  };
  const open = { type: "openReview", proposalId: "a" } as const;

  it("goes on with a newer suggestion about the same person, and still leads back to your pick", () => {
    const store = start();
    const { pick } = store.getSnapshot();
    const closed = store.getSnapshot();
    store.dispatch({ type: "takeNewer", proposalId: "b" });
    expect(store.getSnapshot()).toBe(closed);
    store.dispatch(open);
    store.dispatch({ type: "reviewPerson", person: "people:2", mapId: "cellar" });
    store.dispatch({ type: "takeNewer", proposalId: "b" });
    expect(store.getSnapshot()).toMatchObject({
      mapId: "cellar",
      review: { proposalId: "b", person: "people:2", stepped: true, isNewer: true, away: pick },
    });
    store.dispatch({ type: "closeReview" });
    expect(store.getSnapshot()).toMatchObject({ mapId: "deck", pick: { key: pick?.key } });
  });

  it("goes to someone on another map and back with your pick, your changes and Follow change", () => {
    const store = start();
    store.dispatch({ type: "follow", follow: "change" });
    const { pick, draft } = store.getSnapshot();
    const go = (mapId: string) => {
      store.dispatch({ type: "reviewPerson", person: "people:2", mapId });
      return store.getSnapshot();
    };
    // Without a review there is nobody to go on with.
    expect(go("cellar").mapId).toBe("deck");
    store.dispatch(open);
    expect(go("cellar")).toMatchObject({
      ...{ mapId: "cellar", pick: null, follow: "change", draft },
      review: { proposalId: "a", person: "people:2" },
    });
    expect(go("attic")).toMatchObject({ mapId: "attic", pick: null, draft });
    expect(go("deck")).toMatchObject({ mapId: "deck", pick, draft });
    go("cellar");
    // Another outline there is still about the same review.
    store.dispatch({ ...open, person: "people:3" });
    store.dispatch({ type: "closeReview" });
    expect(store.getSnapshot()).toMatchObject({ mapId: "deck", pick, draft, review: null });
    // A map chosen by hand ends it for good.
    store.dispatch(open);
    go("cellar");
    store.dispatch({ type: "openMap", mapId: "attic" });
    expect(store.getSnapshot()).toMatchObject({ mapId: "attic", pick: null, review: null });
  });

  it("keeps your pick and your changes, and holds the agent off", () => {
    const store = start();
    store.dispatch({ type: "discard" });
    expect(mapBusy(store.getSnapshot())).toBe(false);
    store.dispatch(open);
    expect(mapBusy(store.getSnapshot())).toBe(true);
    const { pick } = store.getSnapshot();
    store.dispatch({ type: "closeReview" });
    expect(store.getSnapshot()).toMatchObject({ review: null, pick });
  });

  it("ends with a pick, another map or the map closing, and never without a map", () => {
    const store = start();
    const ends = [
      { type: "pick", pick: { mapId: "deck", key: "people#1" } },
      { type: "openMap", mapId: "hold" },
      { type: "openMap", mapId: null },
    ] as const;
    for (const end of ends) {
      store.dispatch(open);
      expect(store.getSnapshot().review?.proposalId).toBe("a");
      store.dispatch(end);
      expect(store.getSnapshot().review).toBeNull();
    }
    store.dispatch(open);
    expect(store.getSnapshot().review).toBeNull();
  });

  it("is what Escape leaves after a drag and before full window", () => {
    const store = start();
    store.dispatch({ type: "fill", full: true });
    store.dispatch(open);
    expect(escapeStep(store.getSnapshot())).toEqual({ type: "closeReview" });
    store.dispatch({ type: "closeReview" });
    expect(escapeStep(store.getSnapshot())).toEqual({ type: "fill", full: false });
  });
});
