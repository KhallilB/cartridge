import { describe, expect, it } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor } from "../ipc/types";
import type { FieldLimit, PreviewRecord } from "../outcome/model";
import type { MapLook, MapMark } from "./look";
import {
  type Place,
  groundAt,
  isDrawnAlike,
  lightsOf,
  readPlace,
  sidesOf,
  standsAt,
  takenBack,
} from "./place";

const u8 = (value: number): FieldValue => ({ kind: "u8", value });
const field = (name: string, readonly = false): FieldDescriptor => ({
  name,
  label: name,
  field_type: { kind: "u8" },
  constraints: { min: null, max: null, readonly },
});
const schema = (...fields: FieldDescriptor[]): EntitySchema => ({
  id: "crew",
  label: "Crew",
  fields,
});
const SIZE = { width: 12, height: 8 };
const at = { map: { schema_id: "maps", id: "deck" }, map_name: "Deck", x: 4, y: 3 };
const PLACE = { ...at, x_field: "col", y_field: "line", reach: null, reach_field: null };
type Limits = Readonly<Record<string, FieldLimit>>;
const preview = (place: object | undefined, limits: Limits = {}, col = u8(4)) =>
  ({
    schema_id: "crew",
    entity_id: "7",
    before: {
      record: { schema_id: "crew", id: "7", fields: { col, line: u8(3) } },
      names: {},
      limits,
      outcome: { main: {}, members: [], place },
    },
  }) as unknown as PreviewRecord;
const both = schema(field("col"), field("line"));

describe("readPlace", () => {
  it("finds the two values by the names the game gives them, with the limits it gives", () => {
    const limits = { col: { min: 2, max: 9, reason: null } };
    expect(readPlace(preview(PLACE, limits), both, SIZE)).toEqual({
      ref: { schema_id: "crew", id: "7" },
      x: { field: "col", base: u8(4), min: 2, max: 9 },
      // Without a limit the value could hold 255, but the map ends at 7.
      y: { field: "line", base: u8(3), min: 0, max: 7 },
    });
  });

  it.each([
    ["there is no place", preview(undefined), both],
    ["a value is missing", preview({ ...PLACE, x_field: "row" }), both],
    ["a value can't be changed", preview(PLACE), schema(field("col"), field("line", true))],
    ["a value is no number", preview(PLACE, {}, { kind: "text", value: "4" }), both],
    ["no square is allowed", preview(PLACE, { col: { min: 12, max: 20, reason: null } }), both],
  ])("reads none when %s", (_when, record, kind) => {
    expect(readPlace(record, kind, SIZE)).toBeNull();
  });
});

describe("standsAt", () => {
  const read = readPlace(preview(PLACE), both, SIZE);
  const place = { ...read, rev: 0, locked: false } as Place;
  const draft = (fields: object) => [{ schemaId: "crew", entityId: "7", fields: { ...fields } }];

  it("goes by the draft, but not by a number that is no place", () => {
    expect(standsAt(place, [])).toEqual({ x: 4, y: 3 });
    expect(standsAt(place, draft({ col: u8(6) }))).toEqual({ x: 6, y: 3 });
    expect(standsAt(place, draft({ col: u8(200), line: u8(5) }))).toEqual({ x: 4, y: 5 });
  });

  it("starts from where a newer version has them, when that is known", () => {
    expect(standsAt(place, draft({ line: u8(5) }), { x: 8, y: 1 })).toEqual({ x: 8, y: 5 });
  });
});

it("says what is on a square", () => {
  const door = { kind: "door", name: "Door", x: 1, y: 1, leads_to: null, note: null } as const;
  const look = { ...SIZE, rows: ["###", "#.."], marks: [door, { ...door, x: 0 }] };
  const ground = (x: number, y: number) => groundAt(look as unknown as MapLook, { x, y });
  expect([ground(2, 1), ground(2, 0), ground(1, 1)]).toEqual([[], ["solid square"], ["doorway"]]);
  expect(ground(0, 1)).toEqual(["solid square", "doorway"]);
});

describe("sidesOf", () => {
  const read = readPlace(preview(PLACE), both, SIZE);
  if (!read) throw new Error("no place");
  const ref = { schema_id: "crew", id: "7" };
  const reach = { squares: 4, directions: ["right" as const] };
  const picture = { set: "sprites", id: 1, label: "Cook", field: "look" };
  const cook: MapMark = {
    kind: "person",
    name: "Cook",
    x: 4,
    y: 3,
    leads_to: null,
    note: null,
    record: ref,
    reach,
    picture,
  };
  /** What a draft comes to: their pictures in the record, and how far they see after it. */
  const changed = (was: object | null, is: object | null, sees: object | null) => {
    const half = (main: object | null, seen: object | null) => ({
      ...preview(PLACE).before,
      outcome: { main: { picture: main }, members: [], place: { ...PLACE, reach: seen } },
    });
    return { before: half(was, reach), after: half(is, sees) } as unknown as Place["changed"];
  };
  const place = (more: Partial<Place> = {}): Place => ({ ...read, rev: 1, locked: false, ...more });
  const draft = [{ schemaId: "crew", entityId: "7", fields: { col: u8(6) } }];

  it("has them where they were, and where your changes put them, as those have them look", () => {
    const [shorter, other] = [
      { ...reach, squares: 1 },
      { ...picture, id: 2 },
    ];
    const both = sidesOf(cook, place({ changed: changed(picture, other, shorter) }), draft, 1);
    expect(both).toEqual({
      now: cook,
      after: { ...cook, x: 6, picture: other, reach: shorter },
    });
    // Someone who no longer looks for anyone has no line.
    const blind = sidesOf(cook, place({ changed: changed(picture, picture, null) }), [], 1);
    expect(blind.after.reach).toBeUndefined();
    expect(isDrawnAlike(blind.now, blind.after)).toBe(false);
  });

  it("leaves their sprite alone if the picture of the record is another one", () => {
    const portrait = { ...picture, set: "portraits" };
    const next = changed(portrait, { ...portrait, id: 5 }, reach);
    const { now, after } = sidesOf(cook, place({ changed: next }), [], 1);
    expect(after.picture).toBe(picture);
    expect(isDrawnAlike(now, after)).toBe(true);
    // Their own one is seen, also when nothing else changes.
    const look = sidesOf(
      cook,
      place({ changed: changed(picture, { ...picture, id: 5 }, reach) }),
      [],
      1,
    );
    expect(isDrawnAlike(look.now, look.after)).toBe(false);
  });

  it("has what the map has for all that no change gives them", () => {
    const newer = { ...cook, reach: { ...reach, squares: 2 }, picture: { ...picture, id: 4 } };
    const none = changed(picture, picture, reach);
    expect(sidesOf(newer, place({ changed: none }), [], 2).after).toEqual(newer);
    const all = changed(picture, { ...picture, id: 5 }, null);
    const seen = (sight: boolean, look: boolean) =>
      sidesOf(newer, place({ changed: all, undone: { sight, look } }), [], 2).after;
    expect(seen(true, false)).toEqual({ ...newer, picture: { ...picture, id: 5 } });
    expect(seen(false, true)).toEqual({ ...newer, reach: undefined });
  });

  it("goes by the map until their record is read from its version", () => {
    const moved = { ...cook, y: 5 };
    const { now, after } = sidesOf(moved, place(), draft, 2);
    expect([now.x, now.y, after.x, after.y]).toEqual([4, 5, 6, 5]);
  });

  it("has one side for someone without a place, or with somebody else's", () => {
    const other = place({ ref: { ...ref, id: "8" }, x: { ...read.x, base: u8(9) } });
    for (const at of [null, undefined, other])
      expect(sidesOf(cook, at, draft, 1)).toEqual({ now: cook, after: cook });
  });
});

describe("lightsOf", () => {
  const seen = { ...PLACE, reach_field: "eyes" };
  const main = { picture: { set: "sprites", id: 1, label: "Cook", field: "coat" } };
  /** Someone with these values, whose outcome says what each of them is for. */
  const record = (names: readonly string[], after: object | null = null) => {
    const { before, ...rest } = preview(seen);
    const fields = Object.fromEntries(names.map((name) => [name, u8(1)]));
    const outcome = { main, members: [], place: seen };
    return { ...rest, before: { ...before, record: { ...before.record, fields }, outcome }, after };
  };
  const lights = (from: object) => [...lightsOf(from as PreviewRecord)];

  it("goes by what the outcome says of a value, whatever it is called", () => {
    expect(lights(record(["col", "line", "eyes", "coat", "wage"]))).toEqual([
      ["col", "place"],
      ["line", "place"],
      ["eyes", "sight"],
      ["coat", "look"],
    ]);
  });

  it("has no light for a value that isn't there, or without an outcome", () => {
    expect(lights(record(["col", "line"]))).toEqual([
      ["col", "place"],
      ["line", "place"],
    ]);
    const { before, ...rest } = record(["col"]);
    expect(lights({ ...rest, before: { ...before, outcome: null } })).toEqual([]);
  });
});

it("tells which parts were taken back since, whatever else was", () => {
  const { before, ...rest } = preview({ ...PLACE, reach_field: "eyes" });
  const main = { picture: { set: "sprites", id: 1, label: "Cook", field: "coat" } };
  const outcome = { ...before.outcome, main };
  const edits = { col: u8(6), wage: u8(2), eyes: u8(3), coat: u8(5) };
  const answer = { ...rest, before: { ...before, outcome }, edits } as unknown as PreviewRecord;
  expect(takenBack(answer, { eyes: u8(9), coat: u8(5) })).toEqual({ sight: false, look: false });
  expect(takenBack(answer, { col: u8(6), coat: u8(5) })).toEqual({ sight: true, look: false });
  expect(takenBack(answer, { eyes: u8(3) })).toEqual({ sight: false, look: true });
});
