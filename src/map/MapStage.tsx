import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  type Ref,
  type RefObject,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { pointedAt } from "../approvals/pointedAt";
import type { PictureSource, Pictures } from "../outcome/usePictures";
import { prefersReducedMotion } from "../ui/motionPreference";
import { fly } from "../ui/slide";
import { SPRINGS, type SpringState, stepSpring } from "../ui/springs";
import { MapMarks } from "./MapMarks";
import {
  type Camera,
  type Motion,
  type Rect,
  ZOOM_MIN,
  around,
  changeRect,
  edgePoint,
  fit,
  fitWhole,
  grow,
  hasRoom,
  keepOnMap,
  mapCorner,
  middle,
  nearestOnMap,
  overlaps,
  pan,
  restAt,
  reveal,
  sameCamera,
  sameRect,
  seen,
  settleZoom,
  shift,
  snap,
  squareRect,
  stepCamera,
  stepZoom,
  still,
  toMap,
  toSquare,
  zoomAt,
} from "./camera";
import { type Carry, watchPress } from "./carry";
import { watchHand } from "./hand";
import { SPRITE_ROOM, isIn, markRect, marksArea, marksUnder, spriteRect, withSprite } from "./hit";
import { type MapLook, type MapMark, type Square, markKey, reachSquares, refKey } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";
import {
  type AgentLook,
  type Drag,
  type MapState,
  type MapStore,
  freePlace,
  useMapState,
} from "./mapStore";
import {
  ARROW_PX,
  type Move,
  RINGS_PX,
  type Scene,
  type Suggested,
  composeScene,
  paintArt,
  paintMap,
  watchColour,
  watchDensity,
} from "./paint";
import { type Sides, nearest, sameSquare, standsAt } from "./place";
import type { MapPoint } from "./points";
import { SpriteSets, type Sprites, createSprites } from "./sprites";
import { type MapSuggestion, inSentences, reviewedIn, suggestedInWords } from "./useMapSuggestions";
import { type Path, type Walk, isOnPath, samePath, standStill, stepWalk, takePath } from "./walk";

const FIT_PAD = 8;
/** Closer than this, a small change shows too little of what is around it. */
const NEAR_ZOOM = 3;
/** How long after the last wheel event the hand counts as gone. */
const LET_GO_MS = 150;
/** How long the wheel may turn during a pinch before it counts as over, if the fingers don't move. */
const LOST_MS = 2000;
/** How many pixels of a pan sideways can count against a scroll down that follows it. */
const MAX_LEAD = 100;
/** How far a Fill is when what it settles starts to fade, as nobody sees the rest of it. */
const FULL = 0.95;
/** Less than this of what fades can't be seen. */
const UNSEEN = 0.004;
/** How much of a suggestion is drawn that isn't pointed at. */
const FAINT = 0.45;
const NO_MARKS: readonly MapMark[] = [];
const NO_SUGGESTIONS: readonly MapSuggestion[] = [];
const NO_POINTS: readonly MapPoint[] = [];
/** All there is to know of a square that is shown like someone. */
const A_SQUARE = { kind: "sign", name: "", leads_to: null, note: null } as const;
const wayOf = ({ ghost, to }: Move): Path => ({ from: ghost, to });
const ARROWS: Readonly<Record<string, readonly [number, number]>> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};
const KEYS = Object.keys(ARROWS);

/** Where the camera shows things, as other things can float over the stage. */
export interface MapSpace {
  /** The parts that nothing covers. The one that shows the map largest is used. */
  readonly clear: readonly Rect[];
  /** Whether that is in a filled window. */
  readonly full: boolean;
  /** Whether the list or the editor is beside the map in its panel, and not below it. */
  readonly isBeside?: boolean;
  /** What floats over the stage, and hides whoever is under it. */
  readonly covered: readonly Rect[];
}
type Shown = Pick<MapStageProps, "look" | "unread" | "pickedKey" | "sides" | "showing" | "read"> & {
  readonly art: HTMLCanvasElement;
};
/** What is drawn of a change after its end. */
interface Over {
  readonly move: Move | undefined;
  /** Whoever it was before, whose look can be larger. */
  readonly was: MapMark | undefined;
  readonly isSaved: boolean;
  readonly fill: SpringState;
  readonly left: SpringState;
}
/** A suggestion that is drawn, also while it fades once it is gone. */
interface Outline extends MapSuggestion, Pick<Suggested, "nth"> {
  readonly by: SpringState;
  readonly isGone: boolean;
}
interface StageParts {
  readonly canvas: HTMLCanvasElement;
  readonly box: HTMLElement;
  /** The buttons over the marks. They move with the map. */
  readonly layer: HTMLElement;
  /** What is said about the agent, at the bottom of the free part of the stage. */
  readonly note: HTMLElement;
  readonly sprites: Sprites;
  /** All of the stage, unless its owner says otherwise. */
  readonly space?: RefObject<MapSpace | null> | undefined;
  /** What the stage asks of its owner, always the latest. */
  readonly owner: RefObject<
    Pick<MapStageProps, "canMove" | "onPick" | "canMoveSuggested" | "onMoveSuggested" | "onPointed">
  >;
}

/** Owns what moves: the camera and its frame loop. React only hears where it comes to rest. */
function createStage(parts: StageParts, store: MapStore, mapId: string) {
  const { canvas, box, layer, note, sprites, space, owner } = parts;
  let given: Shown | null = null;
  let scene: Scene | null = null;
  let area: Rect | null = null;
  /** The same of who was just saved or discarded as they were, for as long as `past` is there. */
  let pastArea: Rect | null = null;
  /** Marks or sprites are on their way, so there is more room for now. */
  let waits = false;
  let focusedKey: string | null = null;
  let map: Rect = { x: 0, y: 0, w: 0, h: 0 };
  let clear: Rect = map;
  /** What `clear` was chosen for, when that isn't the whole map. */
  let frame: Rect | null = null;
  /** How far the rest is dimmed, and the sides of what isn't. */
  let veil: readonly SpringState[] = [0, 0, 0, 0, 0].map(still);
  /** Of the canvas, which goes on under what floats over it. */
  let size: Pick<Rect, "w" | "h"> = map;
  let density = 1;
  let full = false;
  let isBeside: boolean | undefined;
  /** Where the last switch to or from a filled window came from, for as long as nothing moved. */
  let came: { readonly from: Camera; readonly to: Camera } | null = null;
  let target: Camera | null = null;
  /** Where the camera was on its way to when someone was grabbed, as it holds still for that. */
  let halted: Camera | null = null;
  /** Where the camera rests in the end. Anything but a hand on the map starts from there. */
  const heading = () => halted ?? target;
  /** Where the spring ends: on whole pixels, or it would step from one to the next at its end. */
  const sharp = (camera: Camera) => snap(camera, clear, density);
  /** To be shown once the stage has a size, if they are still picked by then. */
  let wanted: MapMark | null = null;
  let motion: Motion | null = null;
  let shown: Camera | null = null;
  let raf = 0;
  let last: number | null = null;
  let hand: ReturnType<typeof setTimeout> | undefined;
  /** Moved by hand, and not yet at rest. */
  let loose = false;
  /** Fingers are known to be down, so a pause is not the end. */
  let pinching = false;
  let lost: ReturnType<typeof setTimeout> | undefined;
  /** How much more a pan has gone a way the map can move than a way it can't. */
  let lead = 0;
  let anchor = { x: 0, y: 0 };
  /** As the store last had it. */
  let moving: Drag | null = null;
  /** The pointer that leads it, and how far that is from their square, as a head can be. */
  let grip: {
    x: number;
    y: number;
    readonly by: Square;
    readonly go: (to: Square) => void;
  } | null = null;
  /** The outline that is dragged, and where it is by now. Only a drop changes the suggestion. */
  let taken: { readonly each: MapSuggestion; readonly to: Square } | null = null;
  const isHeld = () => moving !== null || taken !== null;
  let walk: Walk | null = null;
  /** The side that was painted last, to tell when it changes. */
  let side: MapStageProps["showing"] = "after";
  /** A change that was just saved or discarded, which is drawn a little longer. */
  let past: Over | null = null;
  /** Takes away the copy that is on its way to the editor, if there is one. */
  let land = () => {};
  /** Where a pointer is over the map, which also counts while it rests and they walk. */
  let pointer: { readonly x: number; readonly y: number } | null = null;
  let { lit, follow, saved, discards, agentLook, agentDue, review, pointing } = store.getSnapshot();
  let points: readonly MapPoint[] = [];
  /** What the agent read last. It stays while its ring fades. */
  let read: MapStageProps["read"] = null;
  let ring = still(0);
  let outlines: readonly Outline[] = [];
  /** The same as they were told, without a drag. */
  let told: readonly MapSuggestion[] = NO_SUGGESTIONS;
  /** The suggestions that are pointed at. All of one lights together. */
  let pointed: ReadonlySet<string> = new Set();
  /** Whom a card is pointed at for. */
  let fromCard = pointedAt.get("card");
  /** How much of the free part of the stage `note` takes. */
  let noted = 0;

  /** Whom the open review is about, on this map. */
  const reviewed = () =>
    outlines.filter((each) => !each.isGone && each.proposalId === review?.proposalId);
  const whole = () => fitWhole(map, clear, FIT_PAD);
  const least = () => Math.min(ZOOM_MIN, whole().zoom);
  const isWhole = () => store.getSnapshot().follow === "whole";
  const isFollowing = () => store.getSnapshot().follow === "change";
  /** Where `frame` is shown in a part of the stage. The whole map when that comes as close. */
  const viewIn = (part: Rect): Camera => {
    const all = fitWhole(map, part, FIT_PAD);
    if (!frame) return all;
    const near = fit(frame, part, 2 * RINGS_PX);
    const zoom = Math.min(near.zoom, Math.max(NEAR_ZOOM, all.zoom));
    const { w, h } = grow(frame, RINGS_PX / zoom);
    const isShown = w * zoom <= part.w && h * zoom <= part.h;
    return zoom > all.zoom && isShown ? { ...near, zoom } : all;
  };
  /** Where the camera may go: the map, and any heads and rings past it, but not from the whole map. */
  const room = (zoom: number): Rect => {
    if (isWhole() || zoom < ZOOM_MIN) return map;
    // While the marks aren't known, someone may stand at any edge.
    if (!given?.look && !given?.unread) return grow(map, SPRITE_ROOM);
    const suggested = outlines.map(({ mark }) => withSprite(mark, sprites.peek(mark)));
    const others = past && pastArea ? [pastArea, ...suggested] : suggested;
    const all = area && others.reduce(around, area);
    return all ? around(map, grow(all, RINGS_PX / zoom)) : map;
  };
  const keep = (next: Camera) => keepOnMap(next, map, clear, room(next.zoom));

  /** Works out what to draw, when that changes and not on every frame. */
  const compose = () => {
    if (!given) return;
    const { art, look, unread, pickedKey, showing = "after" } = given;
    const key = moving?.key ?? pickedKey;
    const shown = look?.marks.find((mark) => markKey(mark) === key);
    // Someone who is dragged is picked, though that may not have been drawn yet.
    const { sides } = given;
    const { now, after } =
      sides && markKey(sides.now) === key ? sides : { now: shown, after: shown };
    const marks = (look?.marks ?? NO_MARKS).map((mark) =>
      moving && mark === shown ? { ...mark, ...after, ...moving.to } : mark,
    );
    const to = moving?.to ?? after;
    // A copy, as on Now whoever is picked is that very mark.
    const move = now && to && !sameSquare(now, to) ? { ghost: { ...now }, to } : undefined;
    // The store hears of the end first, so the change can still be there once.
    const isSame = past?.move && move && samePath(wayOf(past.move), wayOf(move));
    if (!shown || (move && !isSame)) past = null;
    const drawn = move ?? past?.move;
    const find = (key: string | null) => marks.find((mark) => markKey(mark) === key);
    const focused = find(focusedKey);
    if (!focused) focusedKey = null;
    // The ghost comes first, as the sprite that is kept until the next is read is the last one.
    const all = drawn ? [drawn.ghost, ...marks] : marks;
    const known = sprites.of(all);
    const picked = find(key);
    // Only one side is drawn, but Now and After need the same room.
    const both = [now, after].filter((at) => at !== undefined);
    const gone = past?.was ? [past.was] : [];
    const sizes = new Map(known);
    for (const at of [...both, ...gone]) {
      const sprite = sprites.peek(at);
      if (sprite) sizes.set(at, sprite);
    }
    const isWaiting = (mark: MapMark) => !sizes.has(mark) && sprites.waits(mark);
    area = marksArea([...marks, ...both], sizes, isWaiting);
    pastArea = marksArea(gone, sizes, isWaiting);
    waits = look ? all.some(isWaiting) : !unread;
    scene = composeScene(art, look && { ...look, marks }, known, picked, focused, move);
    if (!picked || !key) {
      walk = null;
      land();
    } else {
      if (walk?.key !== key) [walk, past] = [standStill(key, picked), null];
      const path = drawn && !moving ? wayOf(drawn) : null;
      if (!isOnPath(walk, path)) {
        const turns = past !== null || showing !== side;
        walk = takePath(walk, turns ? path : null, !path || sameSquare(picked, path.from));
      }
    }
    side = showing;
  };
  /** The middle of a square on the stage. */
  const onStage = (camera: Camera, at: Square) => {
    const [corner, box] = [mapCorner(camera, clear), METATILE_PX * camera.zoom];
    return { x: corner.x + (at.x + 0.5) * box, y: corner.y + (at.y + 0.5) * box };
  };
  /** A square or someone on this map, if they are there. */
  const spotOf = ({ key, square }: Pick<AgentLook, "key" | "square">): MapMark | Square | null => {
    const at = square ?? scene?.marks.find((mark) => markKey(mark) === key);
    return at && at.x * METATILE_PX < map.w && at.y * METATILE_PX < map.h ? at : null;
  };
  /** Where the agent means, if that is on this map. */
  const agentAt = () => {
    const look = store.getSnapshot().agentLook;
    return look?.mapId === mapId ? spotOf(look) : null;
  };
  /** Whether the chat or the editor lies over any of a square. */
  const isUnder = (camera: Camera, { x, y }: Square) => {
    const [corner, box] = [mapCorner(camera, clear), METATILE_PX * camera.zoom];
    const at = { x: corner.x + x * box, y: corner.y + y * box, w: box, h: box };
    return space?.current?.covered.some((over) => overlaps(at, over)) ?? false;
  };
  /** Its middle is on the stage, and nothing lies over any of it. */
  const isInView = (camera: Camera, at: Square) => {
    const { x, y } = onStage(camera, at);
    const isOn = x >= 0 && x < size.w && y >= 0 && y < size.h;
    return isOn && !isUnder(camera, at);
  };
  const arrowTo = (camera: Camera) => {
    const at = agentAt();
    if (!at || isInView(camera, at)) return undefined;
    const { x, y } = onStage(camera, at);
    return edgePoint({ ...clear, h: clear.h - noted }, x, y, ARROW_PX + 4);
  };
  const tellAway = () => {
    const at = target && agentAt();
    store.dispatch({ type: "agentAway", on: Boolean(at && target && !isInView(target, at)) });
  };
  /** Whether it is the one that is shown in a review of several, or that a card is pointed at for. */
  const isMeant = (each: MapSuggestion) => {
    const open = reviewed();
    const isShown = open.length > 1 && reviewedIn(open, review) === each;
    const isPointed = ({ proposalId, person }: (typeof fromCard)[number]) =>
      proposalId === each.proposalId && person === each.person;
    return isShown || fromCard.some(isPointed);
  };
  /** Someone's point goes where they are seen, or stays where they were once they are gone. */
  const pinned = () => {
    const all = points.map(({ n, at, record }) => {
      const mark = record && scene?.marks.find((mark) => markKey(mark) === refKey(record));
      const is = mark ? { ...mark, ...paintedAt(mark) } : null;
      const rect = is ? withSprite(is, mark ? sprites.peek(mark) : undefined) : squareRect(at);
      return { n, rect, isSomeone: is !== null, on: mark ?? at };
    });
    return all.map((each, i) => {
      const isHere = ({ on }: typeof each) => sameSquare(on, each.on);
      return { ...each, nth: all.slice(0, i).filter(isHere).length, of: all.filter(isHere).length };
    });
  };
  const draw = () => {
    if (!scene || !motion) return;
    shown = sharp(seen(motion));
    const { picked } = scene;
    const lag = walk && picked && { x: walk.x.value - picked.x, y: walk.y.value - picked.y };
    const [by = 0, x = 0, y = 0, w = 0, h = 0] = veil.map(({ value }) => value);
    const dim = { by, rect: grow({ x, y, w, h }, RINGS_PX / shown.zoom) };
    const over = past && { ...past, fill: past.fill.value, left: past.left.value };
    const more = { lit, size, dim, lag: lag ?? undefined, past: over ?? undefined };
    const at = read && ring.value > UNSEEN ? spotOf(read) : null;
    const agent = {
      read: at ? { at, by: Math.min(1, ring.value) } : undefined,
      arrow: arrowTo(shown),
      suggested: outlines.map((each) => ({
        ...each,
        sprite: sprites.peek(each.mark),
        by: Math.min(1, each.by.value),
        isBright: pointed.has(each.proposalId),
        isLit: isMeant(each),
      })),
    };
    paintMap(canvas, scene, shown, clear, density, { ...more, ...agent, points: pinned() });
  };
  /** One step of dimming what isn't followed. Not in a drag, which can end anywhere. */
  const dimBy = (dt: number) => {
    const goal = isFollowing() && !isHeld() && (scene?.picked || review) ? frame : null;
    const sides = goal && [goal.x, goal.y, goal.w, goal.h];
    // It gets dark around the right part, and then goes along with it.
    if (sides && veil[0]?.value === 0) veil = [0, ...sides].map(still);
    const step = (from: SpringState, i: number) =>
      stepSpring(from, sides?.[i] ?? from.value, SPRINGS.settle, dt, prefersReducedMotion());
    const [by = still(0), ...edges] = veil;
    veil = [
      stepSpring(by, goal ? 1 : 0, SPRINGS.settle, dt, prefersReducedMotion()),
      ...edges.map(step),
    ];
    return veil.some((one) => !one.settled);
  };
  /** One step of the ring around what the agent reads. Someone else's starts again. */
  const ringBy = (dt: number) => {
    const next = given?.read ?? null;
    if (next && next !== read) [read, ring] = [next, still(0)];
    ring = stepSpring(ring, next ? 1 : 0, SPRINGS.arrive, dt, prefersReducedMotion());
    return !ring.settled;
  };
  /** One step of every suggestion: bright for the one pointed at, and away once it is gone. */
  const suggestBy = (dt: number) => {
    const goal = ({ isGone, proposalId }: Outline) =>
      isGone ? 0 : pointed.has(proposalId) ? 1 : FAINT;
    outlines = outlines.flatMap((each) => {
      const by = stepSpring(each.by, goal(each), SPRINGS.arrive, dt, prefersReducedMotion());
      return each.isGone && by.value < UNSEEN ? [] : [{ ...each, by }];
    });
    return outlines.some(({ by }) => !by.settled);
  };
  /** One step of a change that is over. A save fills them first, and then the rest fades. */
  const letPast = (dt: number) => {
    if (!past) return false;
    const step = (from: SpringState, to: number) =>
      stepSpring(from, to, SPRINGS.settle, dt, prefersReducedMotion());
    const fill = past.isSaved ? step(past.fill, 1) : past.fill;
    const isFull = !past.isSaved || fill.value > FULL;
    const left = isFull ? step(past.left, 0) : past.left;
    // The spring goes a little past its end, which would show it all again.
    past = left.value < UNSEEN ? null : { ...past, fill, left };
    // The old place was kept in view until now.
    if (!past && isFollowing()) place();
    return past !== null;
  };
  /** One step of whoever is picked towards their square. Says whether they are still on the way. */
  const goOn = (dt: number) => {
    const picked = scene?.picked;
    if (!walk || !picked) return false;
    const spring = moving && !moving.dropped ? SPRINGS.press : SPRINGS.land;
    walk = stepWalk(walk, picked, spring, dt, prefersReducedMotion());
    return !walk.x.settled || !walk.y.settled;
  };
  const tick = (now: number) => {
    raf = 0;
    if (!motion || !target) return;
    const dt = last === null ? 1 / 60 : (now - last) / 1000;
    motion = stepCamera(motion, sharp(target), dt, prefersReducedMotion());
    const steps = [goOn(dt), dimBy(dt), letPast(dt), ringBy(dt), suggestBy(dt)];
    draw();
    const goesOn = steps.includes(true) || motion.some((one) => !one.settled);
    last = goesOn ? now : null;
    if (goesOn) wake();
    // The map can move under a pointer that doesn't.
    steer();
    point();
  };
  const wake = () => {
    if (raf === 0) raf = requestAnimationFrame(tick);
  };
  /** Puts the buttons where the camera will rest, so a browser scrolls nothing to show one. */
  const turn = (next: Camera) => {
    target = next;
    const { x, y } = mapCorner(next, clear);
    layer.style.transform = `translate(${x}px, ${y}px) scale(${next.zoom})`;
    tellAway();
  };
  /** Bends the movement towards `next`, which is where the camera will rest. */
  const aim = (next: Camera) => {
    halted = null;
    turn(next);
    store.dispatch({ type: "rest", mapId, camera: next, least: least() });
    if (motion) return wake();
    motion = restAt(sharp(next));
    draw();
    // They can have come before the stage had a size.
    if (outlines.length > 0) wake();
  };
  const free = () => store.dispatch({ type: "follow", follow: "free" });
  /** You moved the map, which ends all following. */
  const byHand = () => {
    store.dispatch({ type: "pauseAgent" });
    free();
  };
  const zoomTo = (zoom: number, { x, y }: typeof anchor) => {
    const from = heading();
    if (!from) return;
    if (zoom >= ZOOM_MIN) return aim(keep(zoomAt(from, clear, x, y, zoom - from.zoom)));
    frame = null;
    seat();
    aim(whole());
  };
  /** The fingers of a pinch are there, or known to be gone. */
  const found = () => {
    clearTimeout(lost);
    lost = undefined;
  };
  /** After a pan or a pinch: rests at the nearest sharp zoom, around the same spot. */
  const letGo = () => {
    clearTimeout(hand);
    found();
    pinching = false;
    lead = 0;
    if (!loose || !target) return;
    loose = false;
    zoomTo(settleZoom(target.zoom, least()), anchor);
  };
  const hold = () => {
    clearTimeout(hand);
    halted = null;
    loose = true;
    if (!pinching) hand = setTimeout(letGo, LET_GO_MS);
    byHand();
    wake();
  };

  /** Follows the hand at once, and takes along any movement under way. */
  const panBy = (dx: number, dy: number) => {
    // The end of a pinch can go missing, which would otherwise keep the wheel for good.
    if (pinching) lost ??= setTimeout(letGo, LOST_MS);
    // A pan can start before a pinch has come to rest.
    if (!pinching && target && target.zoom !== store.getSnapshot().camera?.zoom) letGo();
    const next = target && pan(target, map, clear, dx, dy, room(target.zoom));
    if (!next || !target || !motion) return;
    const { cx, cy, zoom } = target;
    motion = shift(motion, (next.cx - cx) * zoom, (next.cy - cy) * zoom);
    turn(next);
    hold();
  };
  const pinch = (by: number, clientX: number, clientY: number, held: boolean) => {
    // WebKit sends no wheel for a pinch it reports itself, so that one is over.
    if (pinching && !held) letGo();
    pinching = held;
    found();
    if (!motion) return;
    const now = seen(motion);
    const at = canvas.getBoundingClientRect();
    // Beside the map there is nothing to hold on to, and zooming there would push it away.
    anchor = nearestOnMap(now, map, clear, clientX - at.left, clientY - at.top);
    const next = zoomAt(now, clear, anchor.x, anchor.y, now.zoom * (by - 1), least());
    if (next.zoom === now.zoom) return;
    turn(next);
    motion = restAt(next);
    hold();
  };

  /** Merely reaching an edge doesn't count, and nor does a stray step halfway through a pan. */
  const takes = (dx: number, dy: number) => {
    if (pinching || !target) return pinching;
    const { across, down } = hasRoom(target, map, clear, room(target.zoom));
    const further = Math.abs(dx) - Math.abs(dy);
    const goes = further > 0 ? across : down;
    const strays = !goes && loose && lead >= 0;
    const step = Math.abs(further);
    lead = goes ? Math.min(MAX_LEAD, Math.max(0, lead) + step) : lead - step;
    return goes || strays;
  };

  const squareAt = (clientX: number, clientY: number) => {
    const at = canvas.getBoundingClientRect();
    return shown && toSquare(shown, clear, clientX - at.left, clientY - at.top);
  };
  /** Where someone is painted, in squares. */
  const paintedAt = (mark: MapMark): Square =>
    walk && mark === scene?.picked ? { x: walk.x.value, y: walk.y.value } : mark;
  /** Who is painted there. The ghost is below them all, and stands for whoever is picked. */
  const marksAt = (clientX: number, clientY: number) => {
    if (!shown || !scene) return [];
    const { marks, picked, move } = scene;
    const at = canvas.getBoundingClientRect();
    const point = toMap(shown, clear, clientX - at.left, clientY - at.top);
    const under = marksUnder(
      move ? [move.ghost, ...marks] : marks,
      scene.sprites,
      point,
      paintedAt,
    );
    return picked && under.includes(picked) ? under.filter((mark) => mark !== move?.ghost) : under;
  };
  /** Tells whether whoever is picked is pointed at. Focus on their button counts as much. */
  const point = () => {
    const { picked, move } = scene ?? {};
    const isUnder = () => {
      const under = pointer ? marksAt(pointer.x, pointer.y) : [];
      // They are painted over everyone, and their ghost under everyone.
      return under.some((mark) => mark === picked) || (under[0] && under[0] === move?.ghost);
    };
    const on = picked && (moving !== null || markKey(picked) === focusedKey || isUnder());
    store.dispatch({ type: "pointAt", on: Boolean(on) });
    pointOut();
  };
  /** Finds the suggestions pointed at: by whoever they are for, or by where they put them. */
  const pointOut = () => {
    if (outlines.length === 0) return pointedAt.set("map", []);
    const under = pointer ? marksAt(pointer.x, pointer.y) : [];
    const top = under.find((mark) => mark === scene?.picked) ?? under[0];
    const keys = [focusedKey, top && markKey(top)];
    const at = pointer && canvas.getBoundingClientRect();
    const spot =
      pointer && at && shown && toMap(shown, clear, pointer.x - at.left, pointer.y - at.top);
    const isUnder = ({ mark }: Outline) => spot && isIn(withSprite(mark, sprites.peek(mark)), spot);
    const found = outlines.filter((each) => keys.includes(each.key) || isUnder(each));
    pointedAt.set(
      "map",
      found
        .filter(({ isGone }) => !isGone)
        .map(({ proposalId, person }) => ({ proposalId, person })),
    );
    const all = [...found, ...reviewed(), ...fromCard];
    const next = new Set(all.map(({ proposalId }) => proposalId));
    if (next.size === pointed.size && [...next].every((id) => pointed.has(id))) return;
    pointed = next;
    wake();
  };
  /** Whose outline is there, the reviewed ones first. Who it is about is not enough. */
  const outlinesAt = (clientX: number, clientY: number) => {
    const at = canvas.getBoundingClientRect();
    const spot = shown && toMap(shown, clear, clientX - at.left, clientY - at.top);
    const isOver = ({ isGone, isTheirs, mark }: Outline) =>
      spot && !isGone && isTheirs && isIn(withSprite(mark, sprites.peek(mark)), spot);
    const isOpen = ({ proposalId, person }: Outline) =>
      proposalId === review?.proposalId ? 1 + Number(person === review.person) : 0;
    return outlines.filter(isOver).sort((a, b) => isOpen(b) - isOpen(a));
  };
  const onPoint = ({ clientX, clientY }: Pick<PointerEvent, "clientX" | "clientY">) => {
    pointer = { x: clientX, y: clientY };
    store.dispatch({ type: "over", on: true });
    point();
  };
  const leave = () => {
    pointer = null;
    store.dispatch({ type: "over", on: false });
    point();
  };
  /** Another finger can still be on the map. The last one to lift lets go. */
  const onLift = ({ targetTouches: [stays] }: TouchEvent) => (stays ? onPoint(stays) : leave());
  const hears = new AbortController();
  const heard = { passive: true, signal: hears.signal };
  canvas.addEventListener("pointermove", onPoint, heard);
  canvas.addEventListener("pointerdown", onPoint, heard);
  canvas.addEventListener("pointerleave", (e) => e.pointerType !== "touch" && leave(), heard);
  canvas.addEventListener("touchend", onLift, heard);
  canvas.addEventListener("touchcancel", onLift, heard);
  /** Asks for the square under the pointer, or under the nearest point of the stage. */
  const steer = () => {
    if (!grip) return;
    const { left, top } = canvas.getBoundingClientRect();
    const x = Math.min(left + size.w - 1, Math.max(left, grip.x));
    const y = Math.min(top + size.h - 1, Math.max(top, grip.y));
    const at = squareAt(x, y);
    if (!at) return;
    const within = (to: number, size: number) => Math.min(size / METATILE_PX - 1, Math.max(0, to));
    const to = { x: within(at.x - grip.by.x, map.w), y: within(at.y - grip.by.y, map.h) };
    grip.go(to);
  };
  /** Takes an outline along, which opens its review. Nothing is written before it is dropped. */
  const carryOutline = (each: MapSuggestion, x: number, y: number, by: Square): Carry => {
    canvas.focus({ preventScroll: true });
    const { proposalId, person, room, to } = each;
    if (review?.proposalId !== proposalId || review.person !== person)
      store.dispatch({ type: "openReview", proposalId, person });
    halt();
    const go = (asked: Square) => {
      const next = room ? nearest(room, asked) : asked;
      if (taken && sameSquare(taken.to, next)) return;
      taken = { each, to: next };
      suggest(told);
    };
    grip = { x, y, by, go };
    if (to) go(to);
    const end = (isDrop: boolean) => () => {
      const last = taken;
      [grip, taken] = [null, null];
      if (isDrop && last) owner.current?.onMoveSuggested?.(each, last.to);
      // A drop that isn't taken puts it back.
      suggest(told);
      refresh();
    };
    return {
      move(x, y) {
        if (grip) Object.assign(grip, { x, y });
        steer();
      },
      end: end(true),
      cancel: end(false),
    };
  };
  /** Takes whoever was pressed along, picked first if they aren't. Null when they can't come. */
  const carryMark = (key: string, x: number, y: number, by: Square): Carry | null => {
    // Text half typed in a box gives way, and Escape and the arrows are for the map from here on.
    canvas.focus({ preventScroll: true });
    const mark = given?.look?.marks.find((mark) => markKey(mark) === key);
    if (!mark) return null;
    if (store.getSnapshot().pick?.key !== key) owner.current?.onPick(mark);
    // Picking them can have put someone else's changes away, or asks first and picks nobody yet.
    store.dispatch({ type: "dragStart", key, from: { x: mark.x, y: mark.y } });
    if (store.getSnapshot().drag?.key !== key) return null;
    grip = { x, y, by, go: (to) => store.dispatch({ type: "dragTo", to }) };
    const drop = (type: "dragEnd" | "dragCancel") => () => {
      grip = null;
      store.dispatch({ type });
    };
    return {
      move(x, y) {
        if (grip) Object.assign(grip, { x, y });
        steer();
      },
      end: drop("dragEnd"),
      cancel: drop("dragCancel"),
    };
  };
  const carryMap = (startX: number, startY: number): Carry => {
    let at = { x: startX, y: startY };
    return {
      move(x, y) {
        panBy(at.x - x, at.y - y);
        at = { x, y };
      },
      end: letGo,
      cancel: letGo,
    };
  };
  const canTake = (each: MapSuggestion) =>
    each.room !== null && owner.current?.canMoveSuggested?.(each) !== false;
  /** Whoever is picked is painted over the rest. Someone below another is picked with a click. */
  const press = watchPress(
    canvas,
    ({ clientX: x, clientY: y }) => {
      if (pointing)
        return () => {
          const map = carryMap(x, y);
          const done = (run: () => void) => () => {
            run();
            owner.current?.onPointed?.();
          };
          return { move: map.move, end: done(map.end), cancel: done(map.cancel) };
        };
      const { pick, place } = store.getSnapshot();
      // Nobody is where the ghost is, so only someone else there can be taken along.
      const under = marksAt(x, y).filter((mark) => mark !== scene?.move?.ghost);
      const mark = under.find((mark) => markKey(mark) === pick?.key) ?? under[0];
      const at = squareAt(x, y);
      const [outline] = outlinesAt(x, y).filter(canTake);
      const isReviewed = review !== null && outline?.proposalId === review.proposalId;
      if (at && outline?.to && (review ? isReviewed : under.length === 0)) {
        const by = { x: at.x - outline.to.x, y: at.y - outline.to.y };
        return () => carryOutline(outline, x, y, by);
      }
      // Nobody else is taken along by mistake.
      if (review) return () => carryMap(x, y);
      const isFree = place === undefined || freePlace(store.getSnapshot());
      const isPicked = mark && markKey(mark) === pick?.key;
      if (!mark || !at || !owner.current?.canMove(mark) || (isPicked && !isFree))
        return () => carryMap(x, y);
      // On the way somewhere, they are taken from where they are, or where they will be.
      const from = sameSquare(at, mark) ? mark : paintedAt(mark);
      const by = { x: at.x - Math.round(from.x), y: at.y - Math.round(from.y) };
      return () => carryMark(markKey(mark), x, y, by);
    },
    {
      pinch: (by, x, y) => pinch(by, x, y, true),
      letGo,
      pan: ({ clientX, clientY }) => carryMap(clientX, clientY),
    },
  );

  /** Holds a map that is still on its way where it is seen, so that it stays under the pointer. */
  const halt = () => {
    letGo();
    if (!motion || !target) return;
    const goal = restAt(sharp(target));
    if (motion.every(({ value }, i) => value === goal[i]?.value)) return;
    halted = target;
    // A pan from here ends at a sharp zoom, around the middle.
    anchor = middle(clear);
    turn(seen(motion));
    motion = restAt(sharp(target));
  };
  /** All of what the open review changes on this map, on either side. */
  const reviewedArea = () =>
    reviewed().reduce<Rect | null>((area, { from, to, mark }) => {
      const at = to ?? mark;
      const reach = given?.look && mark.reach ? reachSquares(given.look, at, mark.reach) : [];
      const all = around(changeRect(from ?? at, at, reach), withSprite(mark, sprites.peek(mark)));
      return area ? around(area, all) : all;
    }, null);
  /** All of what changes about whoever is picked, on either side. Null while that isn't known. */
  const changed = () => {
    if (review) return taken ? null : reviewedArea();
    const { picked } = scene ?? {};
    const look = given?.look;
    if (!picked || !look || moving) return null;
    const { sides } = given ?? {};
    // Both sides, so that the map stays where it is between Now and After.
    const isOurs = sides && markKey(sides.now) === markKey(picked);
    const { now: old, after } = isOurs ? sides : { now: picked, after: picked };
    const now = (past?.isSaved && past.was) || old;
    const reach = [now, after].flatMap((at) => (at.reach ? reachSquares(look, at, at.reach) : []));
    // Each as they look on that side, which need not be equally large.
    return [now, after].reduce(
      (area, at) => {
        const sprite = sprites.peek(at);
        return sprite ? around(area, spriteRect(at, sprite)) : area;
      },
      changeRect(now, after, reach),
    );
  };
  /** After a new size, version or change: keeps your view, or fits what is followed again. */
  const place = () => {
    if (!scene || !clear.w || !clear.h) return;
    letGo();
    const next = isFollowing() ? changed() : null;
    if (next || isWhole()) frame = next;
    seat();
    const held = heading() ?? store.getSnapshot().camera;
    if (next || isWhole() || !held) {
      const view = viewIn(clear);
      aim(next && view.zoom >= ZOOM_MIN ? keep(view) : view);
    } else aim(keep(held));
    if (next) wake();
    if (wanted) bring(wanted);
  };
  /** Moves to the free part of the stage that suits what is shown, which goes on from where it is. */
  const seat = () => {
    if (!box.clientWidth || !box.clientHeight) return;
    const [was, best] = [middle(clear), clearest()];
    const is = middle(best);
    if (motion) motion = shift(motion, is.x - was.x, is.y - was.y);
    clearTo(best);
  };
  /** The note goes along, at the bottom of what is free. */
  const clearTo = (next: Rect) => {
    clear = next;
    Object.assign(note.style, {
      left: `${next.x}px`,
      top: `${next.y}px`,
      width: `${next.w}px`,
      height: `${next.h}px`,
    });
  };
  /** Where the whole map is shown largest, or whatever is followed. */
  const clearest = () => {
    const all = { x: 0, y: 0, w: box.clientWidth, h: box.clientHeight };
    const zoomIn = (part: Rect) => viewIn(part).zoom;
    const larger = (a: Rect, b: Rect) => zoomIn(b) - zoomIn(a) || b.w * b.h - a.w * a.h;
    return [...(space?.current?.clear ?? [all])].sort(larger)[0] ?? all;
  };
  const measure = () => {
    const [w, h] = [box.clientWidth, box.clientHeight];
    if (!w || !h) {
      land();
      return press.cancel();
    }
    const [best, turns] = [clearest(), (space?.current?.full ?? false) !== full];
    const isSame = sameRect(best, clear) && !turns;
    // In its panel the map keeps up with the panel's edges.
    const isDocked = !turns && !full;
    // The list went between beside and below the map, which leaves it other space altogether.
    const jumps = isDocked && space?.current?.isBeside !== isBeside;
    isBeside = space?.current?.isBeside;
    size = { w, h };
    noted = note.firstElementChild?.clientHeight ?? 0;
    // Only the canvas has another size, so nothing on it moves.
    if (isSame && density === (window.devicePixelRatio || 1)) {
      tellAway();
      return draw();
    }
    const picked = given?.look?.marks.find((mark) => markKey(mark) === given?.pickedKey);
    const from = heading();
    const wasSeen = picked && from && sameCamera(from, reveal(from, squareRect(picked), clear));
    // Seen where it was, now around another middle, so it goes on from there.
    const [was, is] = [middle(clear), middle(best)];
    if (motion && !isDocked) motion = shift(motion, is.x - was.x, is.y - was.y);
    if (turns) {
      // Where it was going is somewhere else now.
      land();
      full = !full;
      if (came && sameCamera(from, came.to)) [target, halted] = [came.from, null];
    }
    clearTo(best);
    density = window.devicePixelRatio || 1;
    place();
    // Whoever is being edited stays in view, unless you had moved the map off them.
    if (wasSeen) bring(picked);
    if (jumps && target) {
      motion = restAt(sharp(target));
      draw();
    }
    came = turns && from && target ? { from, to: target } : null;
  };
  const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
  sizes?.observe(box);
  if (note.firstElementChild) sizes?.observe(note.firstElementChild);
  const watches = [
    watchDensity(measure),
    watchColour(canvas, draw),
    watchHand(box, { takes, pan: panBy, pinch, letGo }),
  ];
  measure();

  const refresh = (resized = false) => {
    const waited = waits;
    compose();
    point();
    const holds = halted && isHeld();
    // The extra room is gone. A hand still on the map gets there when it lets go.
    const isDue = halted || isFollowing() || (waited && !waits && !loose);
    if (resized || (isDue && !holds)) place();
    else wake();
    seek();
  };
  /** Goes to what the agent means, if it is due. The whole map and Follow change show what they do. */
  const seek = () => {
    const { agentDue, agentLook } = store.getSnapshot();
    const isKnown = agentLook?.key === null || given?.look || given?.unread;
    if (agentDue && target && scene && isKnown) {
      store.dispatch({ type: "agentReached" });
      const at = agentAt();
      if (at) bring({ ...A_SQUARE, ...at });
    }
    tellAway();
  };
  const bring = (mark: MapMark, sprites = scene?.sprites, isAsked = false) => {
    letGo();
    wanted = target ? null : mark;
    const from = heading();
    if (!from || !sprites || (isFollowing() && !isAsked)) return;
    // Everyone is already in view on the whole map, which must stay whole.
    if (isWhole() || from.zoom < ZOOM_MIN) return;
    const painted = grow(markRect(mark, sprites), RINGS_PX / from.zoom);
    // The square comes last, as it counts most when not all of it fits.
    const next = reveal(reveal(from, painted, clear), squareRect(mark), clear);
    // A map that is held for a drag goes on by itself.
    if (halted && sameCamera(next, from)) return;
    // Someone else can be out of the picture that is followed.
    if (!sameCamera(next, from)) free();
    aim(next);
  };
  /** Whoever is picked, where your changes put them. The map itself hears of those later. */
  const movedMark = (): MapMark | null => {
    const { place, draft, pick } = store.getSnapshot();
    const mark = given?.look?.marks.find((mark) => markKey(mark) === pick?.key);
    return place && mark ? { ...mark, ...standsAt(place, draft) } : null;
  };
  const isCovered = (mark: MapMark) => target !== null && isUnder(target, mark);
  const unsubscribe = store.subscribe(() => {
    const { drag, ...next } = store.getSnapshot();
    const { picked, move } = scene ?? {};
    const isSaved = next.saved !== saved && picked && next.saved?.key === markKey(picked);
    if (isSaved || (next.discards !== discards && move))
      past = {
        move,
        was: given?.sides?.now,
        isSaved: Boolean(isSaved),
        fill: still(0),
        left: still(1),
      };
    if (past || next.lit !== lit || next.follow !== follow) wake();
    const isAgent = next.agentLook !== agentLook || next.agentDue !== agentDue;
    const isOther =
      next.review?.proposalId !== review?.proposalId || next.review?.person !== review?.person;
    // A press belongs to what it began as.
    if (next.pointing !== pointing) press.end();
    ({ lit, follow, saved, discards, agentLook, agentDue, review, pointing } = next);
    if (isOther) {
      press.cancel();
      refresh();
      wake();
    }
    if (isAgent) {
      seek();
      wake();
    }
    if (drag === moving) return;
    if (!moving) halt();
    moving = drag;
    refresh();
    // Dropped under the editor or the chat, they would be gone from sight.
    const mark = drag ? null : movedMark();
    if (mark && isCovered(mark)) bring(mark, sprites.of([mark]));
  });

  const ignoreCards = pointedAt.subscribe(() => {
    if (fromCard === pointedAt.get("card")) return;
    fromCard = pointedAt.get("card");
    pointOut();
    if (outlines.length > 0) wake();
  });

  /** Draws these. It moves nothing else, unless you follow what a review changes. */
  const suggest = (all: readonly MapSuggestion[]) => {
    told = all;
    const isTaken = ({ proposalId, key }: MapSuggestion) =>
      taken?.each.proposalId === proposalId && taken.each.key === key;
    const next = all.map((each) =>
      taken && isTaken(each)
        ? { ...each, to: taken.to, mark: { ...each.mark, ...taken.to } }
        : each,
    );
    const find = (all: readonly MapSuggestion[], { proposalId, key }: MapSuggestion) =>
      all.findIndex((each) => each.proposalId === proposalId && each.key === key);
    const gone = outlines.filter((each) => find(next, each) < 0);
    const known = next.map((each, i) => ({
      ...each,
      by: outlines[find(outlines, each)]?.by ?? still(0),
      isGone: false,
      nth: next.slice(0, i).filter(({ mark }) => sameSquare(mark, each.mark)).length,
    }));
    outlines = [...gone.map((each) => ({ ...each, isGone: true })), ...known];
    pointOut();
    if (review && isFollowing() && !taken) place();
    if (outlines.length > 0) wake();
  };

  return {
    show(next: Shown) {
      const { width: w, height: h } = next.art;
      const resized = map.w !== w || map.h !== h;
      given = next;
      if (wanted && !review && markKey(wanted) !== next.pickedKey) wanted = null;
      map = { x: 0, y: 0, w, h };
      if (resized) frame = null;
      if (resized && box.clientWidth) clearTo(clearest());
      refresh(resized);
    },
    suggest,
    mark(all: readonly MapPoint[]) {
      points = all;
      wake();
    },
    /** Keeps this in view, or stops doing so. Below half a step only the whole map can rest. */
    follow(asked: boolean, what: "whole" | "change" = "whole") {
      letGo();
      // Off its place, it goes back there first.
      const from = heading();
      const on = asked || (isWhole() && !sameCamera(from, whole()));
      const off = from && from.zoom >= ZOOM_MIN ? "free" : "whole";
      const next = on ? what : off;
      store.dispatch({ type: "follow", follow: next });
      if (target && next !== "free") place();
    },
    zoom(by: 1 | -1) {
      letGo();
      const from = heading();
      if (!from) return;
      byHand();
      zoomTo(stepZoom(from.zoom, by, least()), middle(clear));
    },
    /** A quarter of what is in view, each time. */
    nudge([across, down]: readonly [number, number]) {
      letGo();
      const from = heading();
      if (!from) return;
      const [dx, dy] = [(across * clear.w) / 4, (down * clear.h) / 4];
      const next = pan(from, map, clear, dx, dy, room(from.zoom));
      if (!next) return;
      byHand();
      aim(next);
    },
    /** Moves whoever is picked by a square. Says whether they can be moved at all. */
    step([dx, dy]: readonly [number, number]) {
      if (pointing) return true;
      if (review) {
        const each = reviewedIn(reviewed(), review);
        if (!each?.room || !each.to || !canTake(each)) return false;
        if (taken) return true;
        const to = nearest(each.room, { x: each.to.x + dx, y: each.to.y + dy });
        owner.current?.onMoveSuggested?.(each, to);
        const moved = { ...each.mark, ...to };
        bring(moved, sprites.of([moved]));
        return true;
      }
      if (!freePlace(store.getSnapshot())) return false;
      // The pointer says where they go.
      if (moving) return true;
      store.dispatch({ type: "nudge", dx, dy });
      const moved = movedMark();
      if (moved) bring(moved, sprites.of([moved]));
      return true;
    },
    measure,
    /** Sends a copy of whoever was just picked to their name in the editor. */
    fly(to: Element) {
      land();
      const { picked, sprites } = scene ?? {};
      const sprite = picked && sprites?.get(picked);
      const host = box.parentElement;
      // Under a finger they are on their way somewhere else.
      if (!sprite || !shown || !host || moving || isCovered(picked)) return;
      const { zoom } = shown;
      const at = mapCorner(shown, clear);
      const { x, y, w, h } = spriteRect(paintedAt(picked), sprite);
      const [left, top] = [at.x + x * zoom, at.y + y * zoom];
      const [width, height] = [w * zoom, h * zoom];
      if (left + width <= 0 || top + height <= 0 || left >= size.w || top >= size.h) return;
      const [stage, body, name] = [box, host, to].map((el) => el.getBoundingClientRect());
      if (!stage || !body || !name) return;
      const copy = document.createElement("canvas");
      Object.assign(copy, { width: sprite.width, height: sprite.height });
      copy.className = "crt-map-flying";
      copy.getContext("2d")?.drawImage(sprite, 0, 0);
      const [fromX, fromY] = [body.left + host.clientLeft, body.top + host.clientTop];
      const from = { x: stage.left - fromX + left, y: stage.top - fromY + top, width, height };
      const into = { x: name.left - fromX, y: name.top - fromY, width: 0, height: name.height };
      land = fly(copy, host, from, into);
      const where = () => {
        const [on, at] = [host.getBoundingClientRect(), to.getBoundingClientRect()];
        return `${[at.left - on.left, at.top - on.top, on.width, on.height]}`;
      };
      const start = where();
      /** The name can move in many ways, and the copy would then land beside it. */
      const watch = () => {
        if (!copy.isConnected) return;
        if (prefersReducedMotion() || where() !== start) return copy.remove();
        requestAnimationFrame(watch);
      };
      watch();
    },
    reveal: (mark: MapMark) => bring(mark),
    wasDrag: press.wasDrag,
    /** Ends dragging an outline, which puts it back. Says whether there was one. */
    putBack() {
      const isHeld = taken !== null;
      if (isHeld) press.cancel();
      return isHeld;
    },
    refresh: () => refresh(),
    /** Rings what the keyboard is on and brings it into view, but not again for a window's return. */
    focus(mark: MapMark | null) {
      const key = mark && markKey(mark);
      if (key === focusedKey) return;
      focusedKey = key;
      refresh();
      if (mark) bring(mark, scene?.sprites, true);
    },
    squareAt,
    marksAt,
    outlinesAt,
    stop() {
      land();
      press.stop();
      unsubscribe();
      ignoreCards();
      pointedAt.set("map", []);
      hears.abort();
      store.dispatch({ type: "pointAt", on: false });
      store.dispatch({ type: "over", on: false });
      letGo();
      cancelAnimationFrame(raf);
      sizes?.disconnect();
      for (const stop of watches) stop();
    },
  };
}
type Stage = ReturnType<typeof createStage>;
export type MapStageHandle = Pick<
  Stage,
  "follow" | "zoom" | "reveal" | "measure" | "fly" | "putBack"
>;

export interface MapStageProps {
  readonly ref?: Ref<MapStageHandle>;
  readonly mapId: string;
  readonly name: string;
  readonly image: DecodedMapImage;
  /** Null while who and what is on the map isn't known. */
  readonly look: MapLook | null;
  /** That can't be known, so nobody more is coming. */
  readonly unread?: boolean;
  /** The version the map is shown at, where its sprites are read. */
  readonly source: PictureSource;
  readonly pickedKey: string | null;
  /** Whoever is picked before and after your changes, and which of the two `look` has. */
  readonly sides?: Sides | null;
  readonly showing?: MapState["showing"];
  readonly store: MapStore;
  /** Where the camera shows things. All of the stage without it. */
  readonly space?: RefObject<MapSpace | null>;
  /** Whether someone can be moved, as far as is known before they are picked. */
  readonly canMove: (mark: MapMark) => boolean;
  /** Picked with the keyboard, or cleared. */
  readonly onPick: (mark: MapMark | null) => void;
  /** False while the suggestion is being saved or rejected. */
  readonly canMoveSuggested?: (each: MapSuggestion) => boolean;
  /** Someone in a suggestion was put on another square. */
  readonly onMoveSuggested?: (each: MapSuggestion, to: Square) => void;
  /** Clicked: the square, and who is painted there, the top one first. */
  readonly onSquare: (x: number, y: number, under: readonly MapMark[]) => void;
  /** Runs after a pointer drag or off-map click while pointing, so focus can return to chat. */
  readonly onPointed?: () => void;
  /** Your points on this map. */
  readonly points?: readonly MapPoint[];
  /** Clicked twice in a row on ground where nobody and nothing is. */
  readonly onEmptyTwice?: () => void;
  /** What the agent read last in its turn. A new one each time that changes. */
  readonly read?: Pick<AgentLook, "key" | "square"> | null;
  /** What the agent suggests for this map. */
  readonly suggested?: readonly MapSuggestion[];
  /** What is said about the agent, over the map. */
  readonly note?: ReactNode;
}

/** One canvas the size of its space, and one camera over the map. Give each map its own `key`. */
export function MapStage(p: MapStageProps) {
  const { ref, mapId, name, image, look, unread, source, pickedKey, store, onPick } = p;
  const { sides, showing, space, read, suggested = NO_SUGGESTIONS, points = NO_POINTS } = p;
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const note = useRef<HTMLDivElement>(null);
  const stage = useRef<Stage | null>(null);
  /** Whether every click of a double click so far was on empty ground. */
  const onEmpty = useRef(false);
  const [sprites] = useState(createSprites);
  const art = useMemo(() => paintArt(image), [image]);
  const marks = look?.marks ?? NO_MARKS;
  const owner = useRef(p);
  const picked = marks.find((mark) => markKey(mark) === pickedKey);
  const review = useMapState(store, ({ review }) => review);
  const pointing = useMapState(store, ({ pointing }) => pointing);
  const canMove = review
    ? Boolean(reviewedIn(suggested, review)?.room)
    : picked !== undefined && p.canMove(picked);
  const moves = canMove && !pointing;

  useLayoutEffect(() => {
    owner.current = p;
  });
  useLayoutEffect(() => {
    if (!canvas.current || !box.current || !layer.current || !note.current) return;
    const on = { canvas: canvas.current, box: box.current };
    const parts = { ...on, layer: layer.current, note: note.current, sprites, space, owner };
    const mine = createStage(parts, store, mapId);
    stage.current = mine;
    return () => mine.stop();
  }, [mapId, store, sprites, space]);
  useLayoutEffect(
    () => stage.current?.show({ art, look, unread, pickedKey, sides, showing, read }),
    [art, look, unread, pickedKey, sides, showing, read],
  );
  useLayoutEffect(() => stage.current?.suggest(suggested), [suggested]);
  useLayoutEffect(() => stage.current?.mark(points), [points]);
  const words = useMemo(() => {
    const all = new Map<string, string[]>();
    for (const each of suggested)
      all.set(each.key, [...(all.get(each.key) ?? []), suggestedInWords(each)]);
    return new Map([...all].map(([key, words]) => [key, inSentences(words)]));
  }, [suggested]);
  /** Whose pictures are drawn. */
  const pictured = [...marks, ...(sides ? [sides.now, sides.after] : [])];
  useImperativeHandle(ref, () => stage.current as MapStageHandle);

  const onRead = (set: string, pictures: Pictures) => {
    sprites.read(set, pictures);
    stage.current?.refresh();
  };
  const onClick = (e: MouseEvent) => {
    const isDrag = stage.current?.wasDrag(e) ?? false;
    const under = stage.current?.marksAt(e.clientX, e.clientY) ?? [];
    const { pointing } = store.getSnapshot();
    // A point there is on the ground, as nothing is decided.
    const outlined = (!pointing && stage.current?.outlinesAt(e.clientX, e.clientY)) || [];
    // The first of the two can have landed on someone, or ended a pan.
    const isEmpty = !pointing && under.length === 0 && outlined.length === 0;
    onEmpty.current = !isDrag && isEmpty && (e.detail < 2 || onEmpty.current);
    const at = stage.current?.squareAt(e.clientX, e.clientY);
    if (!at || isDrag) {
      if (pointing) p.onPointed?.();
      return;
    }
    // Whoever is under an outline comes first. Again on one square, it is the next one's turn.
    if (under.length > 0 || outlined.length === 0) return p.onSquare(at.x, at.y, under);
    // A double click is about the one that its first click opened.
    if (e.detail > 1) return;
    const isSame = (a: MapSuggestion, b: MapSuggestion | undefined) =>
      a.proposalId === b?.proposalId && a.key === b.key;
    const here = suggested.filter((each) => outlined.some((other) => isSame(each, other)));
    const now = reviewedIn(suggested, review);
    const next = here[(here.findIndex((each) => isSame(each, now)) + 1) % here.length];
    if (!next) return;
    const { proposalId, person } = next;
    store.dispatch({ type: "openReview", proposalId, person });
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      // Escape goes back one level: clear the pick first, close the panel next time.
      const { full, pointing } = store.getSnapshot();
      if (e.repeat || !picked || full || pointing) return;
      e.preventDefault();
      return onPick(null);
    }
    const arrow = ARROWS[e.key];
    if (!arrow || e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.shiftKey) stage.current?.nudge(arrow);
    // Someone else's button is no place to move whoever is picked from.
    else if (
      (e.target as Element).getAttribute("aria-pressed") === "false" ||
      !stage.current?.step(arrow)
    )
      return;
    e.preventDefault();
  };

  return (
    <div ref={box} className="crt-map-stage">
      <div ref={note} className="crt-map-agent">
        <div>{p.note}</div>
      </div>
      <canvas
        ref={canvas}
        tabIndex={0}
        className="crt-map-canvas"
        data-pointing={pointing}
        aria-label={`Map of ${name}, ${image.widthPx / METATILE_PX} by ${image.heightPx / METATILE_PX} squares`}
        aria-keyshortcuts={[...(moves ? KEYS : []), ...KEYS.map((key) => `Shift+${key}`)].join(" ")}
        onClick={onClick}
        onDoubleClick={() => onEmpty.current && p.onEmptyTwice?.()}
        onKeyDown={onKeyDown}
      />
      <MapMarks
        ref={layer}
        marks={marks}
        pickedKey={pickedKey}
        suggested={words}
        onPick={onPick}
        onFocus={(mark) => stage.current?.focus(mark)}
        onKeyDown={onKeyDown}
      />
      <SpriteSets
        source={source}
        marks={[...pictured, ...suggested.map(({ mark }) => mark)]}
        onRead={onRead}
      />
    </div>
  );
}
