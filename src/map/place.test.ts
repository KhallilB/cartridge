import { describe, expect, it } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor } from "../ipc/types";
import type { FieldLimit, PreviewRecord } from "../outcome/model";
import type { MapLook } from "./look";
import { type Place, groundAt, readPlace, standsAt } from "./place";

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
