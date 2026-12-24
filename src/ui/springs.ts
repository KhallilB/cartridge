export type SpringName = "press" | "arrive" | "land" | "settle";

export interface SpringConfig {
  readonly token: string;
  readonly durationMs: number;
  readonly frequency: number;
  readonly damping: number;
}

export interface SpringState {
  readonly value: number;
  readonly velocity: number;
  readonly settled: boolean;
}

// Matches kbui's four published spring curves within 0.3%.
export const SPRINGS: Readonly<Record<SpringName, SpringConfig>> = {
  press: {
    token: "spring-press",
    durationMs: 320,
    frequency: 40.25,
    damping: 0.69,
  },
  arrive: {
    token: "spring-engage",
    durationMs: 360,
    frequency: 29.25,
    damping: 0.835,
  },
  land: {
    token: "spring-snap",
    durationMs: 400,
    frequency: 26.75,
    damping: 0.795,
  },
  settle: {
    token: "spring-exhale",
    durationMs: 640,
    frequency: 13.25,
    damping: 0.93,
  },
};

const SETTLE_EPSILON = 1e-4;

// Closed-form damped harmonic oscillator so frame-rate stepping stays exact.
export function stepSpring(
  state: SpringState,
  target: number,
  config: SpringConfig,
  dtSeconds: number,
  reducedMotion: boolean,
): SpringState {
  if (reducedMotion) {
    return { value: target, velocity: 0, settled: true };
  }
  const t = Math.max(0, Math.min(dtSeconds, 0.1));
  if (t === 0) {
    return state;
  }

  const y0 = state.value - target;
  const v0 = state.velocity;
  const w = config.frequency;
  const z = config.damping;
  let y: number;
  let v: number;

  if (z < 1) {
    const wd = w * Math.sqrt(1 - z * z);
    const decay = Math.exp(-z * w * t);
    const cos = Math.cos(wd * t);
    const sin = Math.sin(wd * t);
    const b = (v0 + z * w * y0) / wd;
    y = decay * (y0 * cos + b * sin);
    v = decay * ((b * wd - z * w * y0) * cos - (y0 * wd + z * w * b) * sin);
  } else if (z === 1) {
    const decay = Math.exp(-w * t);
    const b = v0 + w * y0;
    y = decay * (y0 + b * t);
    v = decay * (b - w * (y0 + b * t));
  } else {
    const r = w * Math.sqrt(z * z - 1);
    const r1 = -z * w + r;
    const r2 = -z * w - r;
    const c1 = (v0 - r2 * y0) / (r1 - r2);
    const c2 = y0 - c1;
    const e1 = Math.exp(r1 * t);
    const e2 = Math.exp(r2 * t);
    y = c1 * e1 + c2 * e2;
    v = c1 * r1 * e1 + c2 * r2 * e2;
  }

  const settled = Math.abs(y) <= SETTLE_EPSILON && Math.abs(v) <= SETTLE_EPSILON;
  return settled
    ? { value: target, velocity: 0, settled: true }
    : { value: target + y, velocity: v, settled: false };
}

const FRAME = 1 / 60;
const MAX_FRAMES = 90;

/** Where a spring on its way to 0 is at each frame. It ends on 0 once within `unseen` of it. */
export function springPath(
  from: SpringState,
  config: SpringConfig,
  unseen: number,
): readonly number[] {
  const path = [from.value];
  let state = from;
  while (path.length < MAX_FRAMES) {
    state = stepSpring(state, 0, config, FRAME, false);
    if (Math.abs(state.value) < unseen && Math.abs(state.velocity * FRAME) < unseen) break;
    path.push(state.value);
  }
  return [...path, 0];
}

/** The same spring after `seconds`, however long that is. */
export function springAfter(from: SpringState, config: SpringConfig, seconds: number): SpringState {
  let state = from;
  for (let left = seconds; left > 0; left -= 0.1)
    state = stepSpring(state, 0, config, Math.min(left, 0.1), false);
  return state;
}
