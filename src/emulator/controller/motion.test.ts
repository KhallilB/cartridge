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

  describe("sheets", () => {
    const outs = (motion: ReturnType<typeof createControllerMotion>) =>
      motion.pose().sheets.map((s) => s.out);
    const shown = (motion: ReturnType<typeof createControllerMotion>) =>
      outs(motion).filter((out) => out > 0.05).length;

    it("brings one out for each record read, and puts them away when nothing comes of it", () => {
      const motion = createControllerMotion();
      for (const [reads, sheets] of [
        [1, 1],
        [2, 2],
        [3, 3],
        [7, 3],
        [0, 0],
      ] as const) {
        motion.showWork({ reads, waiting: false, taken: 0 });
        expect(run(motion, 2).moving).toBe(false);
        expect(shown(motion)).toBe(sheets);
        // Spread sideways, so each one can be counted.
        expect(new Set(motion.pose().sheets.map((s) => s.x)).size).toBe(Math.max(1, sheets));
      }
    });

    it("closes them into one while a suggestion waits", () => {
      const motion = createControllerMotion();
      motion.showWork({ reads: 2, waiting: false, taken: 0 });
      run(motion, 2);
      expect(new Set(outs(motion)).size).toBe(3);
      motion.showWork({ reads: 0, waiting: true, taken: 0 });
      run(motion, 2);
      const [first, ...others] = motion.pose().sheets;
      expect(first?.out).toBeGreaterThan(0.2);
      expect(first?.fill).toBe(0);
      for (const sheet of others) expect(sheet).toEqual(first);
    });

    it("stands just as far out of the cartridge when a newer version has lifted it", () => {
      const motion = createControllerMotion();
      motion.showWork({ reads: 1, waiting: false, taken: 0 });
      run(motion, 2);
      const low = outs(motion)[0] ?? 0;
      motion.showWork({ reads: 1, waiting: false, taken: 0, raised: true });
      run(motion, 2);
      expect((outs(motion)[0] ?? 0) - low).toBeCloseTo(0.095, 3);
      motion.showWork({ reads: 0, waiting: false, taken: 0, raised: true });
      run(motion, 2);
      expect(shown(motion)).toBe(0);
    });

    it("fills an approved one before it goes in, then says it is in and nudges the dock", () => {
      const motion = createControllerMotion();
      motion.showWork({ reads: 0, waiting: true, taken: 0 });
      run(motion, 2);
      motion.showWork({ reads: 0, waiting: false, taken: 1 });
      let fillWhenLeaving = 0;
      let dip = 0;
      for (let t = 0; t < 3; t += FRAME) {
        const moving = motion.advance(FRAME, false);
        const { sheets, dockDip } = motion.pose();
        if ((sheets[0]?.out ?? 0) > 0.3) fillWhenLeaving = sheets[0]?.fill ?? 0;
        if (motion.sheetsIn() === 0) expect(dockDip).toBe(0);
        dip = Math.max(dip, dockDip);
        if (!moving) break;
      }
      expect(fillWhenLeaving).toBeGreaterThan(0.95);
      expect(motion.sheetsIn()).toBe(1);
      expect(dip).toBeGreaterThan(0.01);
      expect(shown(motion)).toBe(0);
      expect(motion.pose().sheets[0]?.fill).toBe(0);
    });

    it("lifts a rejected one away without it going in", () => {
      const motion = createControllerMotion();
      motion.showWork({ reads: 0, waiting: true, taken: 0 });
      run(motion, 2);
      const before = outs(motion)[0] ?? 0;
      motion.showWork({ reads: 0, waiting: false, taken: 0 });
      let faded = 1;
      for (let t = 0; t < 2; t += FRAME) {
        motion.advance(FRAME, false);
        const { sheets, sheetFade } = motion.pose();
        if ((sheets[0]?.out ?? 0) < before - 0.02) break;
        faded = Math.min(faded, sheetFade);
      }
      expect(faded).toBeLessThan(0.1);
      run(motion, 2);
      expect(shown(motion)).toBe(0);
      expect(motion.pose().dockDip).toBe(0);
      expect(motion.pose().sheetFade).toBe(1);
    });

    it("puts another project's sheets away at once, since nothing was rejected", () => {
      const motion = createControllerMotion();
      const work = { reads: 0, waiting: true, taken: 0 };
      motion.showWork({ ...work, projectId: "a" });
      run(motion, 2);
      motion.showWork({ ...work, waiting: false, projectId: "b" });
      expect(shown(motion)).toBe(0);
      expect(run(motion, 0.1).moving).toBe(false);

      // An approval still on its way in must not hold the next project's version back.
      motion.showWork({ ...work, projectId: "b", taken: 1 });
      motion.showWork({ ...work, projectId: "c", taken: 1 });
      expect(motion.sheetsIn()).toBe(1);
      run(motion, 2);
      expect(shown(motion)).toBe(3);
    });

    it("brings the next suggestion out once the approved one is in", () => {
      const motion = createControllerMotion();
      motion.showWork({ reads: 0, waiting: true, taken: 0 });
      run(motion, 2);
      motion.showWork({ reads: 0, waiting: true, taken: 1 });
      run(motion, 3);
      expect(motion.sheetsIn()).toBe(1);
      expect(shown(motion)).toBe(3);
      expect(motion.pose().sheets[0]?.fill).toBe(0);
    });

    it("jumps to the end with reduced motion", () => {
      const motion = createControllerMotion();
      motion.showWork({ reads: 0, waiting: true, taken: 0 });
      motion.advance(FRAME, true);
      expect(shown(motion)).toBe(3);
      motion.showWork({ reads: 0, waiting: false, taken: 1 });
      motion.advance(FRAME, true);
      expect(motion.sheetsIn()).toBe(1);
      expect(shown(motion)).toBe(0);
      expect(motion.pose().dockDip).toBe(0);
    });
  });

  it("stops asking for frames after any mix of presses, handovers and drags", () => {
    // A fixed sequence, so a failure can be repeated.
    let seed = 7;
    const next = (n: number) => {
      seed = (seed * 1103515245 + 12345) % 2147483648;
      return seed % n;
    };
    const motion = createControllerMotion();
    let taken = 0;
    for (let i = 0; i < 300; i++) {
      const what = next(6);
      if (what === 0) motion.setOwner(next(2) ? "human" : "agent");
      if (what === 1) motion.holdKeys("human", next(1024));
      if (what === 2) motion.holdKeys("agent", next(1024));
      if (what === 3) {
        motion.grab(0.8, i * 100);
        motion.drag(0.8 + (next(200) - 100) / 50, i * 100 + 30);
        motion.letGo();
      }
      if (what === 4) {
        taken += next(4) === 0 ? 1 : 0;
        motion.showWork({ reads: next(5), waiting: next(2) === 0, taken });
      }
      run(motion, next(30) / 60);
    }
    motion.holdKeys("human", 0);
    expect(run(motion, 4).moving).toBe(false);
    expect(motion.sheetsIn()).toBe(taken);
  });
});
