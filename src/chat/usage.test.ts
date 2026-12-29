import { beforeEach, describe, expect, it, vi } from "vitest";
import { afterRead, afterReply, limitName, resetWhen } from "./usage";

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

  it("counts days by the calendar, also over the day the clocks change", () => {
    // Clocks in New York went forward in the night of Sunday 2001-04-01.
    vi.stubEnv("TZ", "America/New_York");
    const sunday = Date.parse("2001-04-01T00:30:00-05:00");
    expect(resetWhen(at("2001-04-02T10:00:00-04:00"), sunday, "en-US")).toBe("Monday");
  });

  it("says nothing of a reset it isn't told", () => {
    expect(resetWhen(null, now, "en-US")).toBeNull();
  });
});

describe("what a reply says, over the plan read", () => {
  const now = 0;
  const limit = (minutes: number | null, usedPercent: number, model: string | null = null) => ({
    minutes,
    model,
    usedPercent,
    resetsAt: null,
  });
  const plan = (...limits: ReturnType<typeof limit>[]) => ({ status: "limits" as const, limits });

  it("puts a limit over the one of its length and model, and a new one last", () => {
    const read = plan(limit(300, 40), limit(10_080, 10), limit(10_080, 20, "Made Up"));
    const named = [limit(10_080, 25, "Made Up"), limit(1_440, 5)];
    expect(afterReply(read, named, now)).toEqual(
      plan(limit(300, 40), limit(10_080, 10), limit(10_080, 25, "Made Up"), limit(1_440, 5)),
    );
  });

  it("changes nothing when the reply names none", () => {
    const read = { status: "not_available" as const, limits: [limit(300, 40)] };
    expect(afterReply(read, [], now)).toBe(read);
    expect(afterReply(undefined, [], now)).toBeUndefined();
  });

  it("keeps limits of no known length apart, as they can't be told from each other", () => {
    const two = [limit(null, 10), limit(null, 20)];
    expect(afterReply(undefined, two, now)).toEqual(plan(...two));
    expect(afterReply(plan(...two), [limit(null, 30)], now)).toEqual(plan(...two));
    expect(afterReply(plan(limit(null, 10)), two, now)).toEqual(plan(limit(null, 10)));
    expect(afterReply(plan(limit(null, 10)), [limit(null, 30)], now)).toEqual(
      plan(limit(null, 30)),
    );
  });
});

describe("two reports of one limit, in whichever order they land", () => {
  const RESET = at("2001-02-05T15:00:00Z");
  const now = Date.parse("2001-02-05T09:00:00Z");
  type Report = readonly [usedPercent: number, resetsAt: number | null];
  const limit = ([usedPercent, resetsAt]: Report) => ({
    minutes: 300,
    model: null,
    usedPercent,
    resetsAt,
  });
  const plan = (report: Report) => ({ status: "limits" as const, limits: [limit(report)] });

  it.each<[string, Report, Report, Report]>([
    ["keeps the higher use before one reset", [85, RESET], [79, RESET], [85, RESET]],
    ["allows a minute between two reset times", [85, RESET], [79, RESET + 60], [85, RESET + 60]],
    ["takes a later reset, however little is used", [85, RESET], [5, RESET + 61], [5, RESET + 61]],
    [
      "keeps a later reset over an older one",
      [5, RESET + 18_000],
      [85, RESET],
      [5, RESET + 18_000],
    ],
    ["keeps the reset time a report leaves out", [42, RESET], [85, null], [85, RESET]],
    ["keeps the higher use when the reset time is left out", [85, RESET], [3, null], [85, RESET]],
    ["takes a report's reset time when none was known", [42, null], [50, RESET], [50, RESET]],
    ["drops a reset time that has passed", [85, now / 1000 - 60], [3, null], [3, null]],
  ])("%s", (_, known, told, kept) => {
    expect(afterReply(plan(known), [limit(told)], now)).toEqual(plan(kept));
    // A read that a reply came during.
    expect(afterRead(plan(known), plan(told), now, true)).toEqual(plan(kept));
    // With none, nothing of the old report is left.
    expect(afterRead(plan(known), plan(told), now, false)).toEqual(plan(told));
  });
});
