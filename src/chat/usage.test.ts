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

  it("says nothing of a reset it isn't told", () => {
    expect(resetWhen(null, now, "en-US")).toBeNull();
  });
});

describe("what a reply says, over the plan read", () => {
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
    expect(afterReply(read, named)).toEqual(
      plan(limit(300, 40), limit(10_080, 10), limit(10_080, 25, "Made Up"), limit(1_440, 5)),
    );
  });

  it("changes nothing when the reply names none", () => {
    const read = { status: "not_available" as const, limits: [limit(300, 40)] };
    expect(afterReply(read, [])).toBe(read);
    expect(afterReply(undefined, [])).toBeUndefined();
  });

  it("keeps limits of no known length apart, as they can't be told from each other", () => {
    const two = [limit(null, 10), limit(null, 20)];
    expect(afterReply(undefined, two)).toEqual(plan(...two));
    expect(afterReply(plan(...two), [limit(null, 30)])).toEqual(plan(...two));
    expect(afterReply(plan(limit(null, 10)), two)).toEqual(plan(limit(null, 10)));
    expect(afterReply(plan(limit(null, 10)), [limit(null, 30)])).toEqual(plan(limit(null, 30)));
  });
});

describe("two reports of one limit, in whichever order they land", () => {
  const RESET = at("2001-02-05T15:00:00Z");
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
  ])("%s", (_, known, told, kept) => {
    expect(afterReply(plan(known), [limit(told)])).toEqual(plan(kept));
    expect(afterRead(plan(known), plan(told))).toEqual(plan(kept));
  });
});
