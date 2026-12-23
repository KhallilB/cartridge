import { describe, expect, it } from "vitest";
import { GBA_KEY_BITS } from "../../input";
import { createControllerMotion } from "./motion";

const FRAME = 1 / 60;
const { A, B, Right } = GBA_KEY_BITS;

function run(motion: ReturnType<typeof createControllerMotion>, seconds: number, reduced = false) {
  let peakLift = 0;
  let moving = true;
  for (let t = 0; t < seconds; t += FRAME) {
    moving = motion.advance(FRAME, reduced);
    peakLift = Math.max(peakLift, motion.pose().lift);
  }
  return { peakLift, moving };
}

/** How much of the controller is in the player's colour, from 0 to 1. */
const colour = (motion: ReturnType<typeof createControllerMotion>) => {
  const { from, to } = motion.pose();
  return (to - from) / 2.84;
};

describe("controller motion", () => {
  it("lifts, crosses and comes to rest when the controls are handed to the agent", () => {
    const motion = createControllerMotion();
    motion.setOwner("agent");
    const { peakLift, moving } = run(motion, 3);
    expect(peakLift).toBeGreaterThan(0.2);
    expect(colour(motion)).toBeCloseTo(0, 2);
    expect(motion.pose().lift).toBeCloseTo(0, 2);
    expect(moving).toBe(false);
  });

  it("gives the controls back from the pressed key, without a lift, when the player presses", () => {
    const motion = createControllerMotion("agent");
    motion.holdKeys("agent", B);
    motion.holdKeys("human", A);
    expect(motion.owner).toBe("human");
    expect(motion.held()).toBe(A);
    motion.advance(FRAME, false);
    const { from, to } = motion.pose();
    expect(from).toBeGreaterThan(0.5);
    expect(to).toBeLessThan(1.2);
    expect(run(motion, 3).peakLift).toBeLessThan(0.02);
    expect(colour(motion)).toBeCloseTo(1, 2);
  });

  it("turns back from where it is when the handover is reversed halfway", () => {
    const motion = createControllerMotion();
    motion.setOwner("agent");
    while (colour(motion) > 0.6) motion.advance(FRAME, false);
    const before = colour(motion);
    motion.setOwner("human");
    motion.advance(FRAME, false);
    expect(Math.abs(colour(motion) - before)).toBeLessThan(0.15);
    run(motion, 3);
    expect(colour(motion)).toBeCloseTo(1, 2);
  });

  it("shows only the owner's buttons", () => {
    const motion = createControllerMotion();
    motion.holdKeys("agent", A);
    expect(motion.held()).toBe(0);
    motion.setOwner("agent");
    expect(motion.held()).toBe(A);
  });

  it.each([
    { by: -0.4, owner: "human" },
    { by: -1.6, owner: "agent" },
  ])("dragging by $by leaves the controls with the $owner", ({ by, owner }) => {
    const motion = createControllerMotion();
    motion.grab(0.8, 0);
    for (let i = 1; i <= 20; i++) {
      motion.drag(0.8 + (by * i) / 20, i * 40);
      motion.advance(FRAME, false);
    }
    expect(motion.letGo()).toBe(owner);
    expect(run(motion, 3).moving).toBe(false);
    expect(colour(motion)).toBeCloseTo(owner === "human" ? 1 : 0, 2);
  });

  it("goes straight to the end state with reduced motion", () => {
    const motion = createControllerMotion();
    motion.setOwner("agent");
    motion.holdKeys("agent", Right);
    motion.advance(FRAME, true);
    const { lift, sink } = motion.pose();
    expect(colour(motion)).toBe(0);
    expect(lift).toBe(0);
    expect(sink[4]).toBe(1);
  });

  it("stops asking for frames after any mix of presses, handovers and drags", () => {
    // A fixed sequence, so a failure can be repeated.
    let seed = 7;
    const next = (n: number) => {
      seed = (seed * 1103515245 + 12345) % 2147483648;
      return seed % n;
    };
    const motion = createControllerMotion();
    for (let i = 0; i < 300; i++) {
      const what = next(5);
      if (what === 0) motion.setOwner(next(2) ? "human" : "agent");
      if (what === 1) motion.holdKeys("human", next(1024));
      if (what === 2) motion.holdKeys("agent", next(1024));
      if (what === 3) {
        motion.grab(0.8, i * 100);
        motion.drag(0.8 + (next(200) - 100) / 50, i * 100 + 30);
        motion.letGo();
      }
      run(motion, next(30) / 60);
    }
    motion.holdKeys("human", 0);
    expect(run(motion, 4).moving).toBe(false);
  });
});
