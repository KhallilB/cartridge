import { describe, expect, it } from "vitest";
import { createSharpness } from "./sharpness";

/** Plays `frames` frames, each as long as `secondsAt` says for the current sharpness. */
function play(frames: number, secondsAt: (sharpness: number) => number) {
  const sharpness = createSharpness();
  for (let i = 0; i < frames; i++) sharpness.frame(secondsAt(sharpness.scale()));
  return sharpness.scale();
}

describe("sharpness while moving", () => {
  it("draws smaller when that makes a slow machine keep up", () => {
    expect(play(200, (scale) => (scale === 1 ? 0.033 : 0.016))).toBeLessThan(0.6);
  });

  it("stays sharp when the system caps the frame rate, as Low Power Mode does", () => {
    expect(play(200, () => 0.033)).toBe(1);
  });

  it("draws smaller when that helps, even if it is still not fast", () => {
    expect(play(200, (scale) => (scale === 1 ? 0.05 : 0.026))).toBeLessThan(0.6);
  });

  it("is sharp again in the next movement after one long stall", () => {
    const sharpness = createSharpness();
    for (let i = 0; i < 11; i++) sharpness.frame(0.05);
    for (let i = 0; i < 30; i++) sharpness.frame(0.016);
    sharpness.rest();
    for (let i = 0; i < 30; i++) sharpness.frame(0.016);
    expect(sharpness.scale()).toBe(1);
  });

  it("stops trying once a machine has been slow twice", () => {
    const sharpness = createSharpness();
    for (let move = 0; move < 3; move++) {
      for (let i = 0; i < 40; i++) sharpness.frame(sharpness.scale() === 1 ? 0.033 : 0.016);
      sharpness.rest();
    }
    expect(sharpness.scale()).toBeLessThan(0.6);
  });

  it("stays sharp through a single hitch", () => {
    let n = 0;
    expect(play(200, () => (n++ % 9 === 0 ? 0.05 : 0.016))).toBe(1);
  });
});
