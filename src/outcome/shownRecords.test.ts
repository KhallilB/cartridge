// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, expect, it, vi } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor } from "../ipc/types";
import { RecordChange } from "./RecordChange";
import type { PreviewRecord, RecordView } from "./model";
import {
  type ShownRecord,
  ShownRecordsContext,
  changesIn,
  createShownRecords,
  readShown,
} from "./shownRecords";

afterEach(cleanup);

type Values = Readonly<Record<string, FieldValue>>;
const num = (value: number): FieldValue => ({ kind: "u8", value });
const u8 = (name: string, label: string, readonly = false): FieldDescriptor => ({
  name,
  label,
  field_type: { kind: "u8" },
  constraints: { min: 0, max: 99, readonly },
});
const SCHEMA: EntitySchema = {
  id: "boats",
  label: "Boats",
  fields: [u8("sails", "Sails"), u8("crew", "Crew"), u8("oars", "Oars"), u8("hull", "Hull", true)],
};
const BASE: Values = { sails: num(1), crew: num(2), oars: num(3), hull: num(4) };
const view = (fields: Values): RecordView => ({
  record: { schema_id: "boats", id: "7", fields },
  names: {},
  limits: {},
  outcome: null,
});

/** The record with these edits, and what the game says of them. */
function shownWith(
  edits: Values,
  {
    preview,
    ...more
  }: Partial<Omit<ShownRecord, "preview">> & { preview?: Partial<PreviewRecord> } = {},
): ShownRecord {
  const values = { ...BASE, ...edits };
  const whole = { before: view(BASE), after: view(values), notes: [], error: null, edits };
  return {
    schema: SCHEMA,
    preview: { schema_id: "boats", entity_id: "7", ...whole, ...preview },
    values,
    names: new Map(),
    errors: {},
    failed: null,
    ...more,
  };
}
const wordsOf = (shown: ShownRecord, asked?: readonly string[]) =>
  changesIn(shown, asked).map(({ field, words }) => `${field.name} ${words}`);

it("counts what differs from the game, in the order of the fields", () => {
  expect(wordsOf(shownWith({ oars: num(9), sails: num(5), crew: num(2) }))).toEqual([
    "sails 5",
    "oars 9",
  ]);
  expect(wordsOf(shownWith({}))).toEqual([]);
  // What is only shown can't have been changed.
  expect(wordsOf(shownWith({ hull: num(8) }))).toEqual([]);
});

it("counts the values it is asked about, also one that is put back", () => {
  const shown = shownWith({ sails: num(5), crew: num(6) });
  expect(wordsOf(shown, ["crew", "oars"])).toEqual(["crew 6", "oars 3"]);
});

const { crew: _, ...withoutCrew } = BASE;
const dropped = { after: view({ ...withoutCrew, sails: num(5) }) };
it("leaves out a member that another change drops", () => {
  const edits = { sails: num(5), crew: num(6) };
  const shown = shownWith(edits, { preview: dropped });
  expect(wordsOf(shown)).toEqual(["sails 5"]);
  expect(wordsOf(shown, ["sails", "crew"])).toEqual(["sails 5"]);
  // Nobody knows what is dropped when the change can't be shown, and Save then takes them all.
  expect(wordsOf({ ...shown, failed: "No answer" })).toEqual(["sails 5", "crew 6"]);
});

it("leaves out a value with an error of its own, and keeps the others", () => {
  const shown = shownWith({ sails: num(5), crew: num(6) }, { errors: { crew: "Not a number" } });
  expect(wordsOf(shown)).toEqual(["sails 5"]);
});

const edits = { sails: num(5), crew: num(6) };
it("leaves out the value that the game refuses, until another is typed", () => {
  const preview = { after: null, error: "Crew: too many", edits };
  expect(wordsOf(shownWith(edits, { preview }))).toEqual(["sails 5"]);
  const corrected = { ...BASE, ...edits, crew: num(3) };
  const next = shownWith(edits, { preview, values: corrected, updating: true });
  expect(wordsOf(next)).toEqual(["sails 5", "crew 3"]);
});

it("leaves out every change when the game refuses the record as a whole", () => {
  const preview = { after: null, error: "This boat would sink", edits };
  expect(wordsOf(shownWith(edits, { preview }))).toEqual([]);
  expect(wordsOf(shownWith(edits, { preview }), ["sails", "crew"])).toEqual([]);
});

it("tells what is on screen, without what is half typed, until it is gone", () => {
  const told = createShownRecords();
  const onHalfTyped = vi.fn();
  const { preview, values, ...rest } = shownWith({ sails: num(5), crew: num(6) });
  const card = createElement(RecordChange, {
    ...{ ...rest, preview, values, onHalfTyped, source: "you", locked: false, saved: false },
    onChange: () => {},
  });
  const { unmount } = render(createElement(ShownRecordsContext, { value: told }, card));
  const now = () => [...told.get()].map(([key, shown]) => [key, wordsOf(shown)]);
  expect(now()).toEqual([["boats:7", ["sails 5", "crew 6"]]]);

  const box = screen.getByRole("textbox", { name: "Crew" });
  act(() => box.focus());
  fireEvent.change(box, { target: { value: "" } });
  expect(now()).toEqual([["boats:7", ["sails 5"]]]);
  expect(onHalfTyped).toHaveBeenLastCalledWith("crew");
  // Left, the box goes back to its value.
  act(() => box.blur());
  expect(now()).toEqual([["boats:7", ["sails 5", "crew 6"]]]);
  expect(onHalfTyped).toHaveBeenLastCalledWith(null);

  unmount();
  expect(now()).toEqual([]);
});

it("treats omitted after.availability as empty in readShown instead of keeping stale before", () => {
  const baseShown = shownWith({ sails: num(5), crew: num(6) });
  const upgraded: ShownRecord = {
    ...baseShown,
    preview: {
      ...baseShown.preview,
      before: {
        ...baseShown.preview.before,
        availability: { crew: { state: "can_be_stored", reason: "Needs upgrade." } },
      },
      // Omitted availability on after means every field is now stored.
      after: {
        ...baseShown.preview.before,
        record: { ...baseShown.preview.before.record, fields: { sails: num(5), crew: num(6) } },
      },
    },
  };
  expect(readShown(upgraded).editable.map((f) => f.name)).toContain("crew");
});

it("surfaces newly-appeared fields from after.record.fields without overwriting draft edits", () => {
  const beforeFields: Values = { sails: num(1) };
  const afterFields: Values = { sails: num(5), crew: num(0) };
  const shown: ShownRecord = {
    schema: SCHEMA,
    preview: {
      schema_id: "boats",
      entity_id: "7",
      before: {
        ...view(beforeFields),
        availability: { crew: { state: "can_be_stored", reason: "Needs upgrade." } },
      },
      after: view(afterFields),
      notes: [],
      error: null,
      edits: { sails: num(5) },
    },
    values: { sails: num(5) },
    names: new Map(),
    errors: {},
    failed: null,
  };
  const result = readShown(shown);
  expect(result.values.crew).toEqual(num(0));
  expect(result.editable.map((f) => f.name)).toContain("crew");
});

it("populates newly enabled fields from after.record.fields while preserving draft edits", () => {
  const baseShown = shownWith({ sails: num(5) });
  const upgraded: ShownRecord = {
    ...baseShown,
    values: { sails: num(7) },
    preview: {
      ...baseShown.preview,
      before: {
        ...baseShown.preview.before,
        record: { ...baseShown.preview.before.record, fields: { sails: num(5) } },
        availability: { crew: { state: "can_be_stored", reason: "Needs upgrade." } },
      },
      after: {
        ...baseShown.preview.before,
        record: { ...baseShown.preview.before.record, fields: { sails: num(7), crew: num(4) } },
      },
    },
  };
  const res = readShown(upgraded);
  expect(res.values).toEqual({ sails: num(7), crew: num(4) });
  expect(res.editable.map((f) => f.name)).toEqual(["sails", "crew"]);
});

it("shows preview defaults for replacement member slots instead of stale removed baseline values", () => {
  const memberSchema: EntitySchema = {
    id: "squads",
    label: "Squads",
    members: {
      label: "Crew",
      item_label: "Member",
      min_count: 1,
      max_count: 3,
      groups: [],
      order_field: "crew_order",
      new_slot_sentinel: 255,
      can_add: true,
      can_remove: true,
      can_reorder: true,
    },
    fields: [
      {
        name: "crew_order",
        label: "Order",
        field_type: {
          kind: "list",
          item_type: { kind: "u8" },
          item_constraints: { min: 0, max: 255, readonly: false },
          min_len: 1,
          max_len: 3,
        },
        constraints: { min: null, max: null, readonly: false },
      },
      {
        name: "crew_0_lvl",
        label: "Member 1 level",
        field_type: { kind: "u8" },
        constraints: { min: 1, max: 100, readonly: false },
        display: {
          short_label: "Level",
          group: "Crew",
          member: 0,
          technical: false,
          names: null,
          picture: null,
        },
      },
      {
        name: "crew_1_lvl",
        label: "Member 2 level",
        field_type: { kind: "u8" },
        constraints: { min: 1, max: 100, readonly: false },
        display: {
          short_label: "Level",
          group: "Crew",
          member: 1,
          technical: false,
          names: null,
          picture: null,
        },
      },
    ],
  };
  const orderVal = (...xs: number[]): FieldValue => ({
    kind: "list",
    value: xs.map((v) => ({ kind: "u8", value: v })),
  });
  const replaced: ShownRecord = {
    schema: memberSchema,
    names: new Map(),
    errors: {},
    failed: null,
    // Order cleanup kept baseline crew_1_lvl = 18 when order changed [0, 1] -> [0, 255].
    values: { crew_order: orderVal(0, 255), crew_0_lvl: num(12), crew_1_lvl: num(18) },
    preview: {
      schema_id: "squads",
      entity_id: "0",
      edits: { crew_order: orderVal(0, 255) },
      error: null,
      notes: [],
      before: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: { crew_order: orderVal(0, 1), crew_0_lvl: num(12), crew_1_lvl: num(18) },
        },
        names: {},
        limits: {},
        outcome: null,
      },
      after: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: { crew_order: orderVal(0, 255), crew_0_lvl: num(12), crew_1_lvl: num(1) },
        },
        names: {},
        limits: {},
        outcome: null,
      },
    },
  };
  expect(readShown(replaced).values.crew_1_lvl).toEqual(num(1));
  // Explicit user edit to the replacement slot must still win over preview defaults.
  const edited: ShownRecord = {
    ...replaced,
    values: { ...replaced.values, crew_1_lvl: num(5) },
  };
  expect(readShown(edited).values.crew_1_lvl).toEqual(num(5));
});
