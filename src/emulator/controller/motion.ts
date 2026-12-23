import {
  SPRINGS,
  type SpringConfig,
  type SpringName,
  type SpringState,
  stepSpring,
} from "../../ui/springs";
import type { InputOwner } from "../model";
import { GAME_KEYS, KEYS, OWNER_KEY, SLANT } from "./layout";

/** Half the controller's slanted width: a colour edge parked here is out of sight. */
const EDGE = 1.42;
const LIFT = 0.34;
const PITCH = -0.2;
const SWEEP_PER_SECOND = 10;
/** Dragging moves the colour a little faster than the hand, so one short pull is enough. */
const DRAG_GAIN = 1.55;
/** Light runs along the traces at about 650 px a second. */
export const LIGHT_SPEED = 6.5;
const LONGEST_TRACE = 4.2;
const LIGHT_AFTERGLOW = 0.5;
export const PULSES_PER_KEY = 5;

/** A press or release, as the light it sends towards the cartridge. */
export interface Pulse {
  readonly at: number;
  readonly on: boolean;
  /** Brightness left over when the key was released. */
  readonly from: number;
  readonly owner: InputOwner;
}

export interface ControllerPose {
  readonly time: number;
  readonly lift: number;
  readonly pitch: number;
  readonly yaw: number;
  readonly dockDip: number;
  /** The player's colour covers the controller between these two slanted lines. */
  readonly from: number;
  readonly to: number;
  readonly sink: readonly number[];
  readonly glow: readonly number[];
  readonly pulses: readonly (readonly Pulse[])[];
}

export interface ControllerMotion {
  readonly owner: InputOwner;
  /** Set by the view, which draws again whenever something starts to move. */
  onWake: (() => void) | null;
  setOwner(owner: InputOwner): void;
  /** A press by the player takes the controls at once, before the runtime answers. */
  holdKeys(by: InputOwner, mask: number): void;
  /** The owner's buttons, as a GBA key mask. */
  held(): number;
  subscribe(listener: () => void): () => void;
  pressOwnerKey(down: boolean): void;
  grab(x: number, atMs: number): void;
  drag(x: number, atMs: number): void;
  /** Ends a drag and says who has the controls now. */
  letGo(): InputOwner;
  /** Ends a drag that was interrupted. Whoever had the controls keeps them. */
  cancelDrag(): void;
  /** Moves everything on and says whether another frame is needed. */
  advance(dt: number, reduced: boolean): boolean;
  pose(): ControllerPose;
}

class Axis {
  target: number;
  state: SpringState;
  private readonly config: SpringConfig;

  constructor(value: number, spring: SpringName) {
    this.target = value;
    this.state = { value, velocity: 0, settled: true };
    this.config = SPRINGS[spring];
  }

  get value(): number {
    return this.state.value;
  }

  get moving(): boolean {
    return !this.state.settled || this.state.value !== this.target;
  }

  place(value: number, velocity = 0): void {
    this.state = { value, velocity, settled: false };
  }

  kick(velocity: number): void {
    this.place(this.value, this.state.velocity + velocity);
  }

  step(dt: number, reduced: boolean): void {
    if (this.moving) this.state = stepSpring(this.state, this.target, this.config, dt, reduced);
  }
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const isDown = (mask: number, key: number) => ((mask >> key) & 1) === 1;
const slantedX = (key: number) => {
  const { x, y } = KEYS[key] ?? { x: 0, y: 0 };
  return x + y * SLANT;
};
const nearLine = (key: number, line: number) => Math.exp(-(((slantedX(key) - line) / 0.17) ** 2));
/** False while a colour edge is parked beyond the controller. */
export const lineShows = (line: number) => Math.abs(line) < EDGE - 0.03;

/** Brightness a pulse sends out, `age` seconds after it. The shader repeats this along the trace. */
function brightness(pulse: Pulse | undefined, now: number): number {
  if (!pulse) return 0;
  const age = now - pulse.at;
  if (!pulse.on) return pulse.from * Math.exp(-age / 0.055);
  return 0.34 + 0.66 * Math.exp(-age / 0.1) * clamp(age / 0.02, 0, 1);
}

/** Everything that moves on the controller, with no drawing and no React. */
export function createControllerMotion(initial: InputOwner = "human"): ControllerMotion {
  let owner = initial;
  let time = 0;
  let mask = 0;
  const keys: Record<InputOwner, number> = { human: 0, agent: 0 };
  const listeners = new Set<() => void>();

  const parkedAt = (who: InputOwner) => (who === "human" ? EDGE : -EDGE);
  const from = new Axis(-EDGE, "settle");
  const to = new Axis(parkedAt(initial), "settle");
  const lift = new Axis(0, "land");
  const pitch = new Axis(0, "land");
  const yaw = new Axis(0, "land");
  const dip = new Axis(0, "press");
  const dock = new Axis(0, "land");
  const sink = KEYS.map(() => new Axis(0, "press"));
  const axes = [from, to, lift, pitch, yaw, dip, dock, ...sink];
  const glow: number[] = KEYS.map(() => 0);
  const pulses: Pulse[][] = GAME_KEYS.map(() => []);

  /** The controller is up and the line is crossing. */
  let crossing = false;
  let liftFirst = 0;
  let mustLand = false;
  let hold: { x: number; atMs: number; speed: number } | null = null;

  const cover = () => clamp((to.value - from.value) / (2 * EDGE), 0, 1);
  const wake = () => motion.onWake?.();

  const show = (next: number) => {
    const changed = next ^ mask;
    if (changed === 0) return;
    mask = next;
    GAME_KEYS.forEach((_, i) => {
      if (!isDown(changed, i)) return;
      const on = isDown(next, i);
      const row = pulses[i] ?? [];
      row.unshift({ at: time, on, from: brightness(row[0], time), owner });
      row.length = Math.min(row.length, PULSES_PER_KEY);
      const axis = sink[i];
      if (axis) axis.target = on ? 1 : 0;
    });
    for (const listener of listeners) listener();
  };

  const changeOwner = (next: InputOwner) => {
    show(0);
    owner = next;
    show(keys[owner]);
    for (const listener of listeners) listener();
  };

  const startCrossing = (next: InputOwner) => {
    changeOwner(next);
    from.target = -EDGE;
    crossing = true;
    liftFirst = lift.value > 0.1 ? 0 : 0.06;
    to.target = to.value;
    wake();
  };

  const spreadFrom = (key: number) => {
    const x = slantedX(key);
    from.place(x);
    to.place(x);
    from.target = -EDGE;
    to.target = EDGE;
    crossing = false;
    dip.kick(-1.1);
  };

  const steer = (dt: number) => {
    const goal = parkedAt(owner);
    if (crossing && !hold) {
      if (liftFirst > 0) liftFirst -= dt;
      else to.target += clamp(goal - to.target, -SWEEP_PER_SECOND * dt, SWEEP_PER_SECOND * dt);
      if (Math.abs(to.value - goal) < 0.16) {
        crossing = false;
        to.target = goal;
      }
    }
    const raised = hold ? 0.35 + 0.65 * Math.sin(Math.PI * cover()) : crossing ? 1 : 0;
    let leanX = 0;
    let leanY = 0;
    GAME_KEYS.forEach((k, i) => {
      if (!isDown(mask, i)) return;
      leanX += k.x;
      leanY += k.y;
    });
    lift.target = raised * LIFT;
    pitch.target = raised * PITCH - clamp(leanY, -0.5, 0.5) * 0.03;
    yaw.target = raised * (0.5 - cover()) * 0.44 + clamp(leanX, -1.1, 1.1) * 0.021;
  };

  const land = () => {
    if (lift.value > 0.12) mustLand = true;
    if (!mustLand || crossing || hold || lift.value >= 0.012) return;
    mustLand = false;
    const impact = Math.min(3.2, Math.abs(lift.state.velocity));
    lift.place(0.012, impact * 0.2);
    dock.kick(impact * 0.62);
  };

  const fadeGlow = (dt: number): boolean => {
    let moving = false;
    glow.forEach((level, i) => {
      const goal =
        i === OWNER_KEY ? clamp(sink[i]?.value ?? 0, 0, 1) * 0.8 : isDown(mask, i) ? 1 : 0;
      const gap = goal - level;
      if (Math.abs(gap) <= 0.002) {
        glow[i] = goal;
        return;
      }
      glow[i] = level + gap * (1 - Math.exp(-dt / (gap > 0 ? 0.022 : 0.075)));
      moving = true;
    });
    return moving;
  };

  /** Reduced motion keeps the meaning and drops the journey. */
  const jump = () => {
    crossing = false;
    mustLand = false;
    from.target = -EDGE;
    if (!hold) to.target = parkedAt(owner);
    for (const axis of [lift, pitch, yaw, dip, dock]) axis.target = 0;
    for (const axis of axes) axis.step(1, true);
    sink.forEach((axis, i) => {
      glow[i] = i === OWNER_KEY ? axis.value * 0.8 : axis.value;
    });
  };

  const motion: ControllerMotion = {
    onWake: null,
    get owner() {
      return owner;
    },
    setOwner(next) {
      if (next !== owner) startCrossing(next);
    },
    holdKeys(by, next) {
      keys[by] = next;
      if (by === "human" && owner === "agent" && next !== 0) {
        const first = GAME_KEYS.findIndex((_, i) => isDown(next, i));
        if (cover() < 0.02) {
          changeOwner("human");
          spreadFrom(first);
        } else startCrossing("human");
      }
      if (by !== owner) return;
      show(next);
      wake();
    },
    held: () => mask,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    pressOwnerKey(down) {
      const axis = sink[OWNER_KEY];
      if (axis) axis.target = down ? 1 : 0;
      wake();
    },
    grab(x, atMs) {
      hold = { x, atMs, speed: 0 };
      from.place(-EDGE);
      from.target = -EDGE;
      motion.pressOwnerKey(false);
    },
    drag(x, atMs) {
      if (!hold) return;
      const moved = (x - hold.x) * DRAG_GAIN;
      const seconds = Math.max(0.004, (atMs - hold.atMs) / 1000);
      hold = { x, atMs, speed: (hold.speed + moved / seconds) / 2 };
      to.target = clamp(to.value + moved, -EDGE, EDGE);
      to.place(to.target);
      wake();
    },
    letGo() {
      if (!hold) return owner;
      const speed = clamp(hold.speed, -14, 14);
      hold = null;
      const next = to.value + speed * 0.16 > 0 ? "human" : "agent";
      if (next !== owner) changeOwner(next);
      crossing = true;
      liftFirst = 0;
      to.place(to.value, speed);
      to.target = clamp(to.value + speed * 0.05, -EDGE, EDGE);
      wake();
      return next;
    },
    cancelDrag() {
      if (!hold) return;
      hold = null;
      crossing = true;
      liftFirst = 0;
      to.target = to.value;
      wake();
    },
    advance(dt, reduced) {
      time += dt;
      if (reduced) {
        jump();
        return false;
      }
      steer(dt);
      // Asked before stepping, so the frame that reaches the end is still drawn.
      const moving = crossing || hold !== null || axes.some((axis) => axis.moving);
      for (const axis of axes) axis.step(dt, false);
      land();
      const fading = fadeGlow(dt);
      const lastPulse = Math.max(...pulses.map((row) => row[0]?.at ?? Number.NEGATIVE_INFINITY));
      return moving || fading || time - lastPulse < LONGEST_TRACE / LIGHT_SPEED + LIGHT_AFTERGLOW;
    },
    pose() {
      const lines = [from.value, to.value].filter(lineShows);
      return {
        time,
        lift: Math.max(-0.012, lift.value + dip.value),
        pitch: pitch.value,
        yaw: yaw.value,
        dockDip: dock.value,
        from: from.value,
        to: to.value,
        // Keys dip as the line passes under them.
        sink: sink.map((axis, i) =>
          Math.min(1.25, axis.value + 0.85 * lines.reduce((sum, x) => sum + nearLine(i, x), 0)),
        ),
        glow,
        pulses,
      };
    },
  };
  return motion;
}
