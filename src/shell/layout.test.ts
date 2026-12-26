import { describe, expect, it } from "vitest";
import { CHAT_MIN_PX, hasFillRoom, parseWidths, resolveWidths } from "./layout";

describe("resolveWidths", () => {
  it.each([
    // [available, drawer, dock] => [drawer, dock]
    { name: "gives both panes what they ask for", of: [1552, 380, 400], want: [380, 400] },
    { name: "shrinks the drawer before the chat", of: [1232, 600, 400], want: [352, 400] },
    { name: "then shrinks the dock", of: [1152, 600, 520], want: [280, 392] },
    { name: "ignores a closed drawer", of: [1152, null, 520], want: [0, 520] },
    { name: "ignores a closed dock", of: [1152, 900, null], want: [672, 0] },
    { name: "never goes under a pane's own minimum", of: [1552, 10, 10], want: [280, 320] },
  ])("$name", ({ of: [available, drawer, dock], want }) => {
    const got = resolveWidths(available ?? 0, { drawer: drawer ?? null, dock: dock ?? null });
    expect([got.drawer, got.dock]).toEqual(want);
    expect((available ?? 0) - got.drawer - got.dock).toBeGreaterThanOrEqual(CHAT_MIN_PX);
  });
});

describe("parseWidths", () => {
  it.each([null, "", "{", "[]", '{"dock":-4}', '{"dock":"wide","bytes":null}', '{"dock":1e99}'])(
    "falls back to the defaults for %s",
    (raw) => expect(parseWidths(raw)).toEqual({}),
  );

  it("keeps the widths it understands and drops the rest", () => {
    expect(parseWidths('{"dock":420,"bytes":610,"gone":300}')).toEqual({ dock: 420, bytes: 610 });
  });
});

describe("hasFillRoom", () => {
  it("needs a wide and high enough space, and doesn't flicker around the limit", () => {
    expect([hasFillRoom(848, 568, false), hasFillRoom(847, 900, false)]).toEqual([true, false]);
    expect(hasFillRoom(1392, 567, false)).toBe(false);
    // Once there is room, a few pixels less don't take it away.
    expect([hasFillRoom(832, 552, true), hasFillRoom(831, 900, true)]).toEqual([true, false]);
    expect(hasFillRoom(1392, 551, true)).toBe(false);
  });
});
