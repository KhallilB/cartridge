import { describe, expect, it } from "vitest";
import { KEYS, describeKeys, hitTest, toScene } from "./layout";

describe("controller hit testing", () => {
  // Read off a screenshot of the lit scene, as fractions of its width and height.
  it.each([
    ["A", 0.888, 0.508],
    ["B", 0.806, 0.57],
    ["Right", 0.588, 0.539],
    ["L", 0.517, 0.311],
    ["R", 0.855, 0.316],
    ["Start", 0.72, 0.539],
    ["Owner", 0.687, 0.429],
  ])("finds %s where it is drawn", (name, u, v) => {
    const hit = hitTest(toScene(u, v, false));
    expect(hit?.kind === "key" && KEYS[hit.key]?.name).toBe(name);
  });

  it("tells the body from the table", () => {
    expect(hitTest(toScene(0.758, 0.74, false))).toEqual({ kind: "body" });
    expect(hitTest(toScene(0.2, 0.9, false))).toBeNull();
  });
});

it("names held buttons as a player would say them", () => {
  expect(describeKeys((1 << 4) | (1 << 0))).toBe("Right + A");
});
