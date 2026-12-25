import { SPRINGS, type SpringConfig, type SpringState, stepSpring } from "../ui/springs";
import { still } from "./camera";
import type { Square } from "./look";
import { sameSquare } from "./place";

/** A way between two squares: across, then down. */
export type Path = Readonly<{ from: Square; to: Square }>;
const samePath = (a: Path, b: Path) => sameSquare(a.from, b.from) && sameSquare(a.to, b.to);

/** Where someone is painted, in squares, on the way to where they stand. */
export interface Walk {
  readonly key: string;
  readonly x: SpringState;
  readonly y: SpringState;
  /** The path they are on, and how much of it is behind them, from 0 to 1. */
  readonly path?: Path & { readonly done: SpringState };
}

export const standStill = (key: string, { x, y }: Square): Walk => ({
  key,
  x: still(x),
  y: still(y),
});

/** Sends them along `path` if they rest at its other end. Without it they leave the one they are on. */
export function takePath(walk: Walk, path: Path | null, back: boolean): Walk {
  if (!path) return { ...walk, path: undefined };
  const { x, y } = walk;
  const start = back ? path.to : path.from;
  const isThere = x.settled && y.settled && sameSquare({ x: x.value, y: y.value }, start);
  return isThere ? { ...walk, path: { ...path, done: still(back ? 1 : 0) } } : walk;
}

/** Whether they are on this path, in either direction. */
export const isOnPath = ({ path }: Walk, other: Path | null) =>
  path !== undefined && other !== null && samePath(path, other);

const slower = (state: SpringState, by: number): SpringState => ({
  ...state,
  velocity: state.velocity * by,
});

/** One step along their path, or else straight towards `to` with `spring`. */
export function stepWalk(
  walk: Walk,
  to: Square,
  spring: SpringConfig,
  dt: number,
  reduced: boolean,
): Walk {
  const { key, path } = walk;
  if (!path) {
    const step = (from: SpringState, end: number) => stepSpring(from, end, spring, dt, reduced);
    return { key, x: step(walk.x, to.x), y: step(walk.y, to.y) };
  }
  const { from, to: end } = path;
  const done = stepSpring(path.done, sameSquare(to, from) ? 0 : 1, SPRINGS.settle, dt, reduced);
  if (done.settled) return standStill(key, to);
  const [across, down] = [end.x - from.x, end.y - from.y];
  const length = Math.abs(across) + Math.abs(down);
  const gone = Math.min(1, Math.max(0, done.value)) * length;
  const goesAcross = gone < Math.abs(across);
  const moving = slower({ ...done, value: 0 }, length);
  const [x, y] = [Math.min(gone, Math.abs(across)), Math.max(0, gone - Math.abs(across))];
  return {
    key,
    // Their speed is kept too, for when they leave the path halfway.
    x: {
      ...slower(moving, goesAcross ? Math.sign(across) : 0),
      value: from.x + Math.sign(across) * x,
    },
    y: { ...slower(moving, goesAcross ? 0 : Math.sign(down)), value: from.y + Math.sign(down) * y },
    path: { ...path, done },
  };
}
