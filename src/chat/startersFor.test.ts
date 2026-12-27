import { expect, it } from "vitest";
import type { FieldDescriptor, FieldDisplay } from "../ipc/types";
import type { Outcome, RecordView } from "../outcome/model";
import { startersFor } from "./startersFor";

const field = (
  name: string,
  display: Partial<FieldDisplay> = {},
  readonly = false,
): FieldDescriptor => ({
  name,
  label: name,
  field_type: { kind: "u8" },
  constraints: { min: 0, max: 9, readonly },
  display: {
    short_label: null,
    group: null,
    member: null,
    names: null,
    picture: null,
    technical: false,
    ...display,
  },
});
const place = {
  map: { schema_id: "maps", id: "1" },
  map_name: "Deck",
  ...{ x: 1, y: 1, x_field: "x", y_field: "y", reach: null, reach_field: null },
};
const outcome: Outcome = {
  main: { picture: null, title: { text: "", field: null }, details: [] },
  members: [],
  place,
};
const view = (names: readonly string[], more: Partial<RecordView> = {}): RecordView => ({
  record: {
    schema_id: "s",
    id: "1",
    fields: Object.fromEntries(names.map((name) => [name, { kind: "u8", value: 1 }])),
  },
  names: {},
  limits: {},
  outcome,
  ...more,
});
const all = [
  field("x"),
  field("y"),
  field("coat", { picture: "coats" }),
  field("crew_0", { group: "Night crew", member: 0, picture: "faces" }),
  field("crew_1", { group: "Spare", member: 1 }),
];
const names = all.map(({ name }) => name);
const schema = (fields: readonly FieldDescriptor[]) => ({ id: "s", label: "Boats", fields });
const swap = (name: string, next: FieldDescriptor) => all.map((f) => (f.name === name ? next : f));

it("offers what can be changed, whatever the game calls it", () => {
  expect(startersFor("Tern", schema(all), view(names))).toEqual([
    "Move Tern…",
    "Change how Tern looks…",
    "Change Tern's night crew…",
  ]);
});

const stuck = { min: 1, max: 1, reason: null };
it.each([
  ["a place that is only shown", swap("y", field("y", {}, true)), view(names), "Move"],
  ["no place", all, view(names, { outcome: { ...outcome, place: undefined } }), "Move"],
  ["no outcome", all, view(names, { outcome: null }), "Move"],
  ["a read-only picture", swap("coat", field("coat", { picture: "c" }, true)), view(names), "how"],
  ["a picture with one choice", all, view(names, { limits: { coat: stuck } }), "how"],
  ["a picture this record lacks", all, view(["x", "y", "crew_0"]), "how"],
  ["only a member's picture", swap("coat", field("coat")), view(names), "how"],
  ["a group without members", all, view(["x", "y", "coat"]), "crew"],
])("leaves out a starter for what can't be changed: %s", (_what, fields, seen, word) => {
  const offered = startersFor("Tern", schema(fields), seen);
  expect(offered).toHaveLength(2);
  expect(offered.join()).not.toContain(word);
});

it("takes the first group that can be changed, and keeps capitals that mean something", () => {
  const fields = [
    field("a", { group: "Night crew", member: 0 }, true),
    field("b", { group: "NPC pals", member: 0 }),
  ];
  expect(startersFor("Tern", schema(fields), view(["a", "b"]))).toEqual([
    "Change Tern's NPC pals…",
  ]);
});

it("keeps names and groups to plain words on one line", () => {
  const fields = [field("a", { group: "Crew\n[x]", member: 0 })];
  expect(startersFor("T\u202eern\n]", schema(fields), view(["a"]))).toEqual([
    "Change Tern's crew x…",
  ]);
});
