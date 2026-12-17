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
const MAX_STEP_DT = 1 / 120;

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
  const clampedDt = Math.max(0, Math.min(dtSeconds, 0.1));
  if (clampedDt === 0) {
    return state;
  }
  const substeps = Math.max(1, Math.ceil(clampedDt / MAX_STEP_DT));
  const h = clampedDt / substeps;
  const w = config.frequency;
  const c = 2 * config.damping * w;
  const k = w * w;
  let x = state.value;
  let v = state.velocity;
  for (let i = 0; i < substeps; i += 1) {
    const accel = -k * (x - target) - c * v;
    v += accel * h;
    x += v * h;
  }
  const settled = Math.abs(x - target) <= SETTLE_EPSILON && Math.abs(v) <= SETTLE_EPSILON;
  return settled
    ? { value: target, velocity: 0, settled: true }
    : { value: x, velocity: v, settled: false };
}
