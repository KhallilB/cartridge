import { describe, expect, it } from "vitest";
import { parseRecordView } from "./model";

describe("parseRecordView", () => {
  const view = (detail: object) => ({
    record: { schema_id: "people", id: "0", fields: {} },
    names: {},
    limits: {},
    outcome: {
      main: { picture: null, title: { text: "Mara", field: null }, details: [detail] },
      members: [],
    },
  });
  const detailIn = (detail: object) => {
    const parsed = parseRecordView(view(detail));
    return parsed.ok ? parsed.value.outcome?.main.details[0] : parsed.error;
  };

  it("reads a label, and an outcome from before there were any", () => {
    const part = { text: "35", field: "pace" };
    expect(detailIn({ ...part, label: "Pace" })).toEqual({ ...part, label: "Pace" });
    expect(detailIn(part)).toEqual({ ...part, label: null });
    expect(detailIn({ ...part, label: 4 })).toBe("invalid outcome");
  });
});

describe("parseRecordView for someone on a map", () => {
  const place = {
    map: { schema_id: "areas", id: "3" },
    map_name: "Bellwater Orchard, Lower Terraces",
    x: 11,
    y: 7,
    x_field: "across_at",
    y_field: "down_at",
    reach: { squares: 3, directions: ["up", "left"] },
    reach_field: "sees",
  };
  const linked = { schema_id: "rivals", id: "5" };
  const shared = { text: "2 other wardens change too", records: [linked] };
  const main = { picture: null, title: { text: "Tansy", field: null, label: null }, details: [] };
  const plain = {
    record: { schema_id: "wardens", id: "0", fields: {} },
    names: {},
    limits: {},
    outcome: { main, members: [] },
  };
  const link_problem = "This warden's duel can't be read";
  const view = (outcome: object, more: object = {}) =>
    parseRecordView({ ...plain, outcome: { ...plain.outcome, ...outcome }, ...more });

  it("reads where a person stands, who they fight and who else changes", () => {
    const outcome = { ...plain.outcome, place, linked, link_problem };
    expect(view(outcome, { shared })).toEqual({
      ok: true,
      value: { ...plain, outcome, shared },
    });
    const still = view({ place: { ...place, reach: undefined, reach_field: undefined } });
    expect(still.ok && still.value.outcome?.place).toEqual({
      ...place,
      reach: null,
      reach_field: null,
    });
  });

  it.each([
    { map: { schema_id: "areas", id: 3 } },
    { map_name: null },
    { x: -1 },
    { y: "7" },
    { x_field: null },
    { y_field: undefined },
    { reach: { squares: 3, directions: ["north"] } },
    { reach: { squares: 1.5, directions: [] } },
    { reach_field: 4 },
  ])("refuses an outcome whose place can't be read: %j", (bad) => {
    expect(view({ place: { ...place, ...bad } })).toEqual({ ok: false, error: "invalid outcome" });
  });

  it("refuses a link, its problem or a shared list that can't be read", () => {
    const badOutcome = { ok: false, error: "invalid outcome" };
    expect(view({ linked: { schema_id: "rivals" } })).toEqual(badOutcome);
    expect(view({ link_problem: 3 })).toEqual(badOutcome);
    for (const bad of [{ text: "x" }, { text: 1, records: [] }, { text: "x", records: [{}] }])
      expect(view({}, { shared: bad })).toEqual({ ok: false, error: "invalid shared list" });
  });

  it("reads a record without a place, link or shared list as before", () => {
    const nulls = { place: null, linked: null, link_problem: null };
    for (const parsed of [view({}), view(nulls, { shared: null })])
      expect(parsed.ok && parsed.value).toStrictEqual(plain);
  });
});
