import { beforeEach, describe, expect, it, vi } from "vitest";
import { limitName, resetWhen } from "./usage";

beforeEach(() => {
  vi.stubEnv("TZ", "UTC");
});

const at = (iso: string) => Date.parse(iso) / 1000;

describe("usage words", () => {
  it.each<[number | null, string | null, string]>([
    [300, null, "5-hour limit"],
    [10_080, null, "Weekly limit"],
    [10_080, "Made Up", "Weekly limit for Made Up"],
    [1_440, null, "Daily limit"],
    [43_200, null, "30-day limit"],
    [90, null, "90-minute limit"],
    [null, null, "Plan limit"],
  ])("names a limit by how long it runs: %s %s", (minutes, model, name) => {
    expect(limitName({ minutes, model })).toBe(name);
  });

  // 2001-02-05 is a Monday.
  const now = Date.parse("2001-02-05T09:00:00Z");
  it.each<[string, string]>([
    ["2001-02-05T15:40:00Z", "at 3:40 PM"],
    ["2001-02-06T01:00:00Z", "Tuesday"],
    ["2001-02-11T23:00:00Z", "Sunday"],
    ["2001-02-12T08:00:00Z", "February 12"],
  ])("says when a limit starts over: %s", (reset, when) => {
    expect(resetWhen(at(reset), now, "en-US")?.replace(/\s/g, " ")).toBe(when);
  });

  it("says nothing of a reset it isn't told", () => {
    expect(resetWhen(null, now, "en-US")).toBeNull();
  });
});
