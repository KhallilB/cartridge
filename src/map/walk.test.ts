import { expect, it } from "vitest";
import { SPRINGS } from "../ui/springs";
import type { Square } from "./look";
import { type Walk, isOnPath, standStill, stepWalk, takePath } from "./walk";

const [HOME, THERE] = [
  { x: 2, y: 4 },
  { x: 6, y: 7 },
];
const PATH = { from: HOME, to: THERE };
const at = ({ x, y }: Walk): Square => ({ x: x.value, y: y.value });
const step = (walk: Walk, to: Square, reduced = false) =>
  stepWalk(walk, to, SPRINGS.land, 1 / 60, reduced);
/** Every place on the way, until they stand still. */
function follow(start: Walk, to: Square) {
  const seen: Square[] = [];
  let walk = start;
  while ((!walk.x.settled || !walk.y.settled || seen.length === 0) && seen.length < 400) {
    walk = step(walk, to);
    seen.push(at(walk));
  }
  return { seen, walk };
}

it("goes across, then down, and the same way back", () => {
  const there = follow(takePath(standStill("a", HOME), PATH, false), THERE);
  expect(there.seen.length).toBeGreaterThan(10);
  // Always on one of the two legs.
  expect(there.seen.every(({ x, y }) => y === 4 || x === 6)).toBe(true);
  expect(there.seen.some(({ x }) => x > 3 && x < 5)).toBe(true);
  expect(there.seen.some(({ y }) => y > 5 && y < 6)).toBe(true);
  expect(there.walk).toEqual(standStill("a", THERE));
  const back = follow(takePath(there.walk, PATH, true), HOME);
  expect(back.seen.every(({ x, y }) => y === 4 || x === 6)).toBe(true);
  expect(back.walk).toEqual(standStill("a", HOME));
});

it("turns back halfway without a jump", () => {
  let walk = takePath(standStill("a", HOME), PATH, false);
  for (let i = 0; i < 8; i++) walk = step(walk, THERE);
  const before = at(walk);
  // It keeps its speed, so it goes a little further before it turns.
  const turned = step(walk, HOME);
  expect(Math.abs(at(turned).x - before.x) + Math.abs(at(turned).y - before.y)).toBeLessThan(0.8);
  expect(isOnPath(turned, PATH)).toBe(true);
  expect(follow(turned, HOME).walk).toEqual(standStill("a", HOME));
});

it("leaves the path for somewhere else from where it is, at the speed it has", () => {
  let walk = takePath(standStill("a", HOME), PATH, false);
  for (let i = 0; i < 5; i++) walk = step(walk, THERE);
  const [before, last] = [at(walk), at(walk).x];
  const next = step(walk, THERE);
  const left = takePath(walk, null, false);
  expect([at(left), left.path]).toEqual([before, undefined]);
  expect(left.x.velocity / 60).toBeCloseTo(at(next).x - last, 1);
  expect(left.y.velocity).toBe(0);
  expect(follow(left, { x: 0, y: 0 }).walk).toEqual(standStill("a", { x: 0, y: 0 }));
});

it("takes the path only from the end they stand on, and else leaves the one they are on", () => {
  const elsewhere = standStill("a", { x: 5, y: 5 });
  expect(takePath(elsewhere, PATH, false).path).toBeUndefined();
  expect(takePath(standStill("a", HOME), PATH, true).path).toBeUndefined();
  let walk = takePath(standStill("a", THERE), PATH, true);
  for (let i = 0; i < 6; i++) walk = step(walk, HOME);
  const next = { from: HOME, to: { x: 0, y: 1 } };
  const bent = takePath(walk, next, false);
  expect([at(bent), bent.path]).toEqual([at(walk), undefined]);
  const { seen, walk: end } = follow(bent, next.to);
  let last = at(walk);
  for (const now of seen) {
    expect(Math.abs(now.x - last.x) + Math.abs(now.y - last.y)).toBeLessThan(2);
    last = now;
  }
  expect(end).toEqual(standStill("a", next.to));
});

it("tells two paths from the same square apart", () => {
  const walk = takePath(standStill("a", HOME), PATH, false);
  expect(isOnPath(walk, { from: { ...HOME }, to: { ...THERE } })).toBe(true);
  expect(isOnPath(walk, { from: HOME, to: { x: 6, y: 6 } })).toBe(false);
  expect(isOnPath(walk, { from: { x: 2, y: 5 }, to: THERE })).toBe(false);
});

it("is there at once with reduced motion, also halfway", () => {
  const walk = step(takePath(standStill("a", HOME), PATH, false), THERE);
  expect(step(walk, THERE, true)).toEqual(standStill("a", THERE));
});
