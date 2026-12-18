import { describe, expect, it } from "vitest";
import { SPRINGS, stepSpring } from "./springs";

describe("Cartridge real spring physics", () => {
  it("matches kbui's four published spring frequencies and damping ratios", () => {
    expect(SPRINGS.press).toEqual({
      token: "spring-press",
      durationMs: 320,
      frequency: 40.25,
      damping: 0.69,
    });
    expect(SPRINGS.arrive).toEqual({
      token: "spring-engage",
      durationMs: 360,
      frequency: 29.25,
      damping: 0.835,
    });
    expect(SPRINGS.land).toEqual({
      token: "spring-snap",
      durationMs: 400,
      frequency: 26.75,
      damping: 0.795,
    });
    expect(SPRINGS.settle).toEqual({
      token: "spring-exhale",
      durationMs: 640,
      frequency: 13.25,
      damping: 0.93,
    });
  });

  it("converges smoothly to target without divergence", () => {
    let state = { value: 0, velocity: 0, settled: false };
    for (let i = 0; i < 120; i += 1) {
      state = stepSpring(state, 1, SPRINGS.land, 1 / 60, false);
    }
    expect(state.settled).toBe(true);
    expect(state.value).toBe(1);
    expect(state.velocity).toBe(0);
  });

  it("preserves momentum when reversed mid-flight without jumping", () => {
    let state = { value: 0, velocity: 0, settled: false };
    for (let i = 0; i < 6; i += 1) {
      state = stepSpring(state, 1, SPRINGS.arrive, 1 / 60, false);
    }
    const beforeReverse = state;
    expect(beforeReverse.velocity).toBeGreaterThan(0);

    const firstReversedStep = stepSpring(beforeReverse, 0, SPRINGS.arrive, 1 / 60, false);
    expect(Math.abs(firstReversedStep.value - beforeReverse.value)).toBeLessThan(0.25);
    expect(firstReversedStep.velocity).toBeLessThan(beforeReverse.velocity);
  });

  it("snaps directly to end state when reducedMotion is enabled", () => {
    const next = stepSpring(
      { value: 0.2, velocity: 4, settled: false },
      1,
      SPRINGS.settle,
      1 / 60,
      true,
    );
    expect(next).toEqual({ value: 1, velocity: 0, settled: true });
  });

  it("matches analytical spring trajectories within 0.3% across 60 Hz frame steps for all four presets", () => {
    const analytical = (t: number, w: number, z: number): number => {
      const wd = w * Math.sqrt(1 - z * z);
      const decay = Math.exp(-z * w * t);
      return 1 - decay * (Math.cos(wd * t) + ((z * w) / wd) * Math.sin(wd * t));
    };

    for (const cfg of Object.values(SPRINGS)) {
      let state = { value: 0, velocity: 0, settled: false };
      for (let frame = 1; frame <= 12; frame += 1) {
        state = stepSpring(state, 1, cfg, 1 / 60, false);
        const expected = analytical(frame / 60, cfg.frequency, cfg.damping);
        expect(Math.abs(state.value - expected)).toBeLessThan(0.003);
      }
    }
  });
});
