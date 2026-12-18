import { describe, expect, it } from "vitest";
import { hexRows, parseOffset, parseRomDiff, parseRomRegion } from "./hexModel";

describe("hexModel", () => {
  it("lays bytes out in 16-byte rows with a printable column", () => {
    const bytes = [...Array(16).keys(), 0x41, 0x7e, 0x7f, 0xff];
    expect(hexRows(0x1f0, bytes)).toEqual([
      {
        offset: "0x000001F0",
        hex: "00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F",
        text: "................",
      },
      { offset: "0x00000200", hex: "41 7E 7F FF", text: "A~.." },
    ]);
  });

  it.each([
    ["1f0", 0x1f0],
    [" 0x1F0 ", 0x1f0],
    ["", null],
    ["xyz", null],
    ["-1", null],
    ["12 34", null],
  ])("reads the offset %j as %j", (text, expected) => {
    expect(parseOffset(text)).toBe(expected);
  });

  it.each([
    ["a byte above 255", { bytes: [256] }],
    ["fewer bytes than it claims", { bytes: [], len: 1 }],
    ["no revision", { rev: null }],
  ])("rejects a region with %s", (_label, change) => {
    const region = { project_id: "p", rev: 0, offset: 0, len: 1, bytes: [1] };
    expect(parseRomRegion(region).ok).toBe(true);
    expect(parseRomRegion({ ...region, ...change }).ok).toBe(false);
  });

  it("rejects a diff whose next page would not move forward", () => {
    const diff = {
      project_id: "p",
      from_rev: 0,
      to_rev: 1,
      hunks: [{ offset: 8, base_bytes: [1], new_bytes: [2] }],
      total_hunks: 2,
      truncated: true,
      next_offset: 9,
    };
    expect(parseRomDiff(diff).ok).toBe(true);
    expect(parseRomDiff({ ...diff, next_offset: 8 }).ok).toBe(false);
  });
});
