import { expect, it } from "vitest";
import { canBeSeen } from "./words";

it("finds nothing to see in the same characters as the runtime does", () => {
  const unseen = Array.from({ length: 0x110000 }, (_, code) => code).filter(
    (code) => (code < 0xd800 || code > 0xdfff) && !canBeSeen(String.fromCodePoint(code)),
  );
  // `byte_suggestions_tests.rs` counts the same.
  expect([unseen.length, unseen.reduce((sum, code) => sum + code, 0)]).toEqual([4262, 3770287874]);
});

it("sees text that has some unseen characters in it", () => {
  expect(canBeSeen("\u{200B}\u{3164} \u{FEFF}")).toBe(false);
  expect(canBeSeen("")).toBe(false);
  expect(canBeSeen("\u{FEFF}Lives")).toBe(true);
  expect(canBeSeen("\u{1F468}\u{200D}\u{1F469}")).toBe(true);
});
