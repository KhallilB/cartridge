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
