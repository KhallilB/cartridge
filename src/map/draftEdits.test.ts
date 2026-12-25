import { describe, expect, it } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { PreviewRecord } from "../outcome/model";
import { mergeEdit, rebaseEdits, withoutSaved } from "./draftEdits";

const u8 = (value: number): FieldValue => ({ kind: "u8", value });
const person = { schema_id: "people", id: "lower:1" };
const fight = { schema_id: "enemies", id: "lower:1" };
const edit = (schemaId: string, fields: Record<string, FieldValue>) => ({
  schemaId,
  entityId: "lower:1",
  fields,
});
const read = (schema_id: string, fields: Record<string, FieldValue>): PreviewRecord => ({
  schema_id,
  entity_id: "lower:1",
  before: { record: { schema_id, id: "lower:1", fields }, names: {}, limits: {}, outcome: null },
  after: null,
  notes: [],
  error: null,
  edits: {},
});

describe("mergeEdit", () => {
  it("keeps each record's values apart, also under one id", () => {
    const one = mergeEdit([], person, "x", u8(3), u8(2));
    const both = mergeEdit(one, fight, "level", u8(9), u8(8));
    expect(mergeEdit(both, person, "y", u8(5), u8(4))).toEqual([
      edit("enemies", { level: u8(9) }),
      edit("people", { x: u8(3), y: u8(5) }),
    ]);
  });

  it("drops a value put back to what it was, and then the record", () => {
    const draft = [edit("people", { x: u8(3), y: u8(5) })];
    const less = mergeEdit(draft, person, "x", u8(2), u8(2));
    expect(less).toEqual([edit("people", { y: u8(5) })]);
    expect(mergeEdit(less, person, "y", u8(4), u8(4))).toEqual([]);
  });
});

describe("rebaseEdits", () => {
  it("drops only what the new version already has", () => {
    const draft = [edit("people", { x: u8(3) }), edit("enemies", { level: u8(9), hp: u8(40) })];
    const now = [read("people", { x: u8(3) }), read("enemies", { level: u8(9), hp: u8(50) })];
    expect(rebaseEdits(draft, now)).toEqual([edit("enemies", { hp: u8(40) })]);
  });

  it("gives back the same list when nothing is dropped, also for a record that isn't read", () => {
    const draft = [edit("people", { x: u8(3) })];
    expect(rebaseEdits(draft, [read("people", { x: u8(2) })])).toBe(draft);
    expect(rebaseEdits(draft, [read("enemies", { x: u8(3) })])).toBe(draft);
    const other = { ...read("people", { x: u8(3) }), entity_id: "lower:2" };
    expect(rebaseEdits(draft, [other])).toBe(draft);
  });
});

describe("withoutSaved", () => {
  it("keeps a value that was changed again after it was sent", () => {
    const draft = [edit("people", { x: u8(4), y: u8(5) }), edit("enemies", { x: u8(3) })];
    const saved = [edit("people", { x: u8(3), y: u8(5) })];
    expect(withoutSaved(draft, saved)).toEqual([
      edit("people", { x: u8(4) }),
      edit("enemies", { x: u8(3) }),
    ]);
  });
});
