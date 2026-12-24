import { describe, expect, it } from "vitest";
import { factInWords, factsOf, readingInWords } from "./facts";
import type { Outcome, OutcomePart, OutcomePiece } from "./model";

const part = (text: string, field: string | null = null, label?: string): OutcomePart => ({
  text,
  field,
  label,
});
const piece = (title: OutcomePart, ...details: OutcomePart[]): OutcomePiece => ({
  picture: null,
  title,
  details,
});
const stat = (name: string, text: string, field = name) => piece(part(name), part(text, field));
const outcome = (details: readonly OutcomePart[], members: readonly OutcomePiece[]): Outcome => ({
  main: { ...piece(part("Copper Hook")), details },
  members,
});
const ALL = { main: true, members: true };
/** Each fact as "label: now > after". */
const seen = (now: Outcome, after: Outcome | null) =>
  factsOf(now, after, ALL).map(
    ({ label, now, after }) => `${label ?? "-"}: ${now ?? "none"} > ${after ?? "none"}`,
  );

describe("factsOf", () => {
  it("says each label once, with what it is now and after", () => {
    const now = outcome([part("17", "force", "Force"), part("22", "weight", "Weight")], []);
    const after = outcome([part("21", "force", "Force"), part("22", "weight", "Weight")], []);
    expect(seen(now, after)).toEqual(["Force: 17 > 21", "Weight: 22 > 22"]);
    expect(seen(now, null)).toEqual(["Force: 17 > 17", "Weight: 22 > 22"]);
    expect(factsOf(now, after, ALL)[0]?.opens).toBe("force");
  });

  it("compares by value, then by label, then by place", () => {
    const now = [part("Catches ropes"), part("64%", null, "Aim"), part("28 days", "days")];
    const moved = [part("28 days", "days"), part("71%", null, "Aim"), part("Catches ropes")];
    expect(seen(outcome(now, []), outcome(moved, []))).toEqual([
      "-: Catches ropes > Catches ropes",
      "Aim: 64% > 71%",
      "-: 28 days > 28 days",
    ]);
    expect(seen(outcome([part("Swift")], []), outcome([part("Slow")], []))).toEqual([
      "-: Swift > Slow",
    ]);
  });

  it("never compares two things that only share a place", () => {
    const now = outcome([part("17", "force", "Force"), part("28 days", "days")], []);
    const after = outcome([part("Warms hands"), part("28 days", "days")], []);
    expect(seen(now, after)).toEqual([
      "-: none > Warms hands",
      "Force: 17 > none",
      "-: 28 days > 28 days",
    ]);
  });

  it("uses a member's title as its label, and puts a new one after the one before it", () => {
    const now = outcome([], [stat("Grip", "14"), stat("Wit", "20")]);
    const after = outcome(
      [],
      [stat("Grip", "37"), stat("Breath", "26", "trade"), stat("Wit", "20")],
    );
    expect(seen(now, after)).toEqual(["Grip: 14 > 37", "Breath: none > 26", "Wit: 20 > 20"]);
    expect(seen(after, now)).toEqual(["Grip: 37 > 14", "Breath: 26 > none", "Wit: 20 > 20"]);
  });

  it("tells facts from the same value apart by their labels", () => {
    const now = outcome([], [stat("Reach", "2", "sort"), stat("Force", "7", "sort")]);
    const after = outcome([], [stat("Force", "3", "sort")]);
    expect(seen(now, after)).toEqual(["Reach: 2 > none", "Force: 7 > 3"]);
  });

  it("keeps a member's other details as smaller facts", () => {
    const member = (total: string, gain: string) =>
      outcome([], [piece(part("Pace"), part(total, "pace"), part(gain, "pace_gain", "Gain"))]);
    const [pace] = factsOf(member("35", "30%"), member("7", "40%"), ALL);
    expect(pace?.more).toEqual([
      { label: "Gain", now: "30%", after: "40%", opens: "pace_gain", more: [] },
    ]);
    // One that has just appeared says so once.
    const [added] = factsOf(outcome([], []), member("35", "30%"), ALL);
    expect(added).toMatchObject({ now: null, after: "35", more: [{ now: "30%", after: "30%" }] });
  });

  it("shows a title that is itself a value as the value", () => {
    const crew = (name: string) =>
      outcome([], [piece(part(name, "crew_0"), part("2 years", "years_0"))]);
    const [fact] = factsOf(crew("Ada"), crew("Bo"), ALL);
    expect(fact).toMatchObject({ label: null, now: "Ada", after: "Bo", opens: "crew_0" });
    expect(fact?.more).toMatchObject([{ now: "2 years", after: "2 years", opens: "years_0" }]);
  });

  it("still uses a title as the label when it opens the same value as its first detail", () => {
    const pace = (total: string) => outcome([], [piece(part("Pace", "pace"), part(total, "pace"))]);
    expect(factsOf(pace("35"), pace("7"), ALL)).toEqual([
      { label: "Pace", now: "35", after: "7", opens: "pace", more: [] },
    ]);
  });

  it("keeps both names when a label itself changes", () => {
    const now = outcome([], [stat("Blade", "5", "force")]);
    const after = outcome([], [stat("Hammer", "5", "force")]);
    expect(seen(now, after)).toEqual(["Hammer: Blade 5 > 5"]);
  });

  it("leaves out what is shown another way", () => {
    const both = outcome([part("17", "force", "Force")], [stat("Grip", "14")]);
    expect(factsOf(both, null, { main: false, members: true })).toHaveLength(1);
    expect(factsOf(both, null, { main: false, members: false })).toEqual([]);
  });
});

it("says a fact in words", () => {
  expect(factInWords({ label: "Pace", now: "35", after: "7" })).toBe("Pace 35 to 7");
  expect(factInWords({ label: "Pace", now: "35", after: "35" })).toBe("Pace 35");
  expect(factInWords({ label: null, now: "28 days", after: "19 days" })).toBe("28 days to 19 days");
  expect(factInWords({ label: "Breath", now: null, after: "26" })).toBe("Breath None to 26");
  const lives = { label: "Coins 10 to 99, Lives", now: "3", after: "5" };
  expect(readingInWords(lives, "before")).toBe("Coins 10 to 99, Lives: before 3, after 5");
  expect(readingInWords({ ...lives, after: "3" }, "now")).toBe("Coins 10 to 99, Lives: 3");
});
