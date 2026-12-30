import { useSyncExternalStore } from "react";
import type { AgentFocus } from "../approvals/model";
import type { RecordEdit } from "../approvals/model";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema } from "../ipc/types";
import type { PreviewRecord, RecordRef } from "../outcome/model";
import { type Camera, ZOOM_MIN, sameCamera } from "./camera";
import { dropFields, mergeEdit, rebaseEdits, withoutSaved } from "./draftEdits";
import { type MapLook, type MapMark, type Square, markKey } from "./look";
import { type Lit, type Place, moveTo, nearest, sameSquare, standsAt } from "./place";

/** Someone or something on a map. `key` is its `markKey`. */
export interface Pick {
  readonly mapId: string;
  readonly key: string;
  /** Until they are on screen, when picked somewhere else than on the map. */
  readonly bring?: boolean;
}

/** Someone on their way to another square, which changes nothing yet. */
export interface Drag {
  readonly key: string;
  readonly from: Square;
  readonly to: Square;
  /** They left their square, and are moved also if they are dropped back on it. */
  readonly away?: true;
  /** Let go before it was known whether they can be moved. */
  readonly dropped?: boolean;
}

export interface Review {
  readonly proposalId: string;
  /** Whose values it shows, by the key of their record. Missing until its card has read them. */
  readonly person?: string | undefined;
  /** Whether it went on from the first it showed, so it stays beside a map that can't be drawn. */
  readonly stepped?: boolean | undefined;
  /** Until whom it is about is in view, when opened somewhere else than on the map. */
  readonly bring?: boolean | undefined;
  /** It took the place of the one that was open. */
  readonly isNewer?: boolean | undefined;
  /** Your pick on the map it was opened from, for when it closes on another. */
  readonly away?: Pick | undefined;
}

/** Whoever your changes are to, as version `rev` of a map had them. */
interface MadeFor {
  readonly mapId: string;
  readonly rev: number;
  readonly mark: MapMark;
}

/** Changes that lost their record, as someone else can have its id now. */
export interface SetAside {
  readonly name: string;
  /** None when it was only half-typed text. */
  readonly edits: readonly RecordEdit[];
}

/** What the agent points to: someone, a square, or with neither the whole map. */
export interface AgentLook {
  readonly mapId: string;
  /** Its `markKey`. */
  readonly key: string | null;
  readonly square: Square | null;
  /** Of the event that said so. A later one counts. */
  readonly seq: number;
}

export interface MapState {
  readonly mapId: string | null;
  /** Always on the open map. Only you change it. */
  readonly pick: Pick | null;
  /** What is kept in view: the whole map, or what changes about whoever is picked. Moving or
   * zooming by hand makes it "free". */
  readonly follow: "whole" | "change" | "free";
  /** Where the camera rests, or is on its way to rest. Never a passing position. */
  readonly camera: Camera | null;
  /** The smallest zoom it can rest at here. */
  readonly least: number;
  /** Your unsaved changes. They outlast a new version and the map itself. */
  readonly draft: readonly RecordEdit[];
  readonly madeFor: MadeFor | null;
  /** Kept until you have seen them. */
  readonly setAside: readonly SetAside[];
  /** How often they were discarded, which half-typed text goes by. */
  readonly discards: number;
  /** Whoever was saved last, and as which version. */
  readonly saved: { readonly key: string; readonly as: number } | null;
  /** Of whoever is picked. Undefined until it is read, and null when they can't be moved. */
  readonly place: Place | null | undefined;
  /** Always of whoever is picked. */
  readonly drag: Drag | null;
  /** Whether the map has whoever is picked as the game does, or as your changes do. */
  readonly showing: "now" | "after";
  /** What the values pointed at in the editor are on the map. */
  readonly lit: readonly Lit[];
  /** Whether whoever is picked is pointed at on the map. */
  readonly pointed: boolean;
  /** Whether the map is to fill the window. Another map can open in it. */
  readonly full: boolean;
  /** Kept apart from your pick, also while another map is open. Null when it isn't on a map. */
  readonly agentLook: AgentLook | null;
  /** What the agent points to instead, when that isn't on a map. */
  readonly agentRecord: AgentFocus | null;
  /** You moved the map by hand, so it doesn't follow the agent for now. */
  readonly agentPaused: boolean;
  /** The map goes to what the agent points to, once that is there. */
  readonly agentDue: boolean;
  /** What the agent points to is on this map, but out of view where the camera rests. */
  readonly agentAway: boolean;
  /** The suggestion that is open in the editor's place. Your pick and changes wait behind it. */
  readonly review: Review | null;
  /** Someone in a suggestion is held, and not dropped yet. */
  readonly carried: boolean;
  /** Whether a click on the map points at what is there, and never picks or moves it. */
  readonly pointing: boolean;
  /** Why pointing is unavailable on the open map, or null while pointing is allowed. */
  readonly unpointableReason: string | null;
  /** Bumped when "Ask about this" explicitly re-includes the picked chip in chat. */
  readonly askSeq: number;
  /** Who on this map gets the keyboard, once they are there. It isn't a pick. */
  readonly shows: string | null;
  /** Whether a pointer rests on the map. */
  readonly over: boolean;
  /** A pointer is over the panel, so nothing may take its place. */
  readonly near: boolean;
}

export type MapAction =
  | { readonly type: "openMap"; readonly mapId: string | null }
  | { readonly type: "pick"; readonly pick: Pick }
  | { readonly type: "clearPick" }
  | {
      readonly type: "change";
      readonly ref: RecordRef;
      readonly field: string;
      readonly value: FieldValue;
      /** What the game has, which is no change. */
      readonly base: FieldValue | undefined;
      readonly clearFields?: readonly string[];
    }
  | {
      readonly type: "clearField";
      readonly ref: RecordRef;
      readonly fields: readonly string[];
    }
  | { readonly type: "discard" }
  | {
      readonly type: "saved";
      readonly edits: readonly RecordEdit[];
      readonly saved: NonNullable<MapState["saved"]>;
    }
  /** A newer version was read, which may already have some of the changes. */
  | {
      readonly type: "rebase";
      readonly now: readonly PreviewRecord[];
      readonly schemas?: readonly EntitySchema[];
    }
  /** The open map was read. */
  | {
      readonly type: "read";
      readonly look: MapLook;
      readonly rev: number;
      /** Whether anything of yours is unsaved, half-typed text too. */
      readonly isChanged: boolean;
      /** Whether ids can be someone else's since the changes were made. */
      readonly canMove: boolean;
    }
  | { readonly type: "seenSetAside" }
  | { readonly type: "place"; readonly key: string; readonly place: MapState["place"] }
  | { readonly type: "dragStart"; readonly key: string; readonly from: Square }
  | { readonly type: "dragTo"; readonly to: Square }
  | { readonly type: "dragEnd" }
  | { readonly type: "dragCancel" }
  | { readonly type: "nudge"; readonly dx: number; readonly dy: number }
  | { readonly type: "show"; readonly showing: MapState["showing"] }
  | { readonly type: "light"; readonly lit: MapState["lit"] }
  | { readonly type: "pointAt"; readonly on: boolean }
  | { readonly type: "fill"; readonly full: boolean }
  | { readonly type: "follow"; readonly follow: MapState["follow"] }
  | {
      readonly type: "rest";
      readonly mapId: string;
      readonly camera: Camera;
      readonly least: number;
    }
  | { readonly type: "agentLook"; readonly look: AgentLook | null; readonly record?: AgentFocus }
  | { readonly type: "pauseAgent" }
  | { readonly type: "resumeAgent" }
  /** `isAsked` when you want to, which also ends Follow change. Loses the pick on another map. */
  | { readonly type: "goToAgent"; readonly isAsked?: boolean }
  | { readonly type: "agentReached" }
  | { readonly type: "agentAway"; readonly on: boolean }
  /** Shows someone without picking them. Another map loses the pick, which asks before this. */
  | { readonly type: "lookAt"; readonly mapId: string; readonly key: string }
  | { readonly type: "lookedAt" }
  /** On the open map. */
  | ({ readonly type: "openReview" } & Omit<Review, "away" | "stepped" | "isNewer">)
  /** Its card says whom it starts with. */
  | { readonly type: "reviewStarts"; readonly person: string }
  /** Goes on with someone else in it, on their map. */
  | { readonly type: "reviewPerson"; readonly person: string; readonly mapId: string }
  /** Goes on with the suggestion that replaced the open one, about the same person if it can. */
  | { readonly type: "takeNewer"; readonly proposalId: string }
  | { readonly type: "carry"; readonly on: boolean }
  | { readonly type: "closeReview" }
  /** Whom it is about is in view now. */
  | { readonly type: "reviewShown" }
  | { readonly type: "startPointing" }
  | { readonly type: "stopPointing" }
  | { readonly type: "setUnpointable"; readonly reason: string | null }
  | { readonly type: "includePick" }
  | { readonly type: "over"; readonly on: boolean }
  | { readonly type: "near"; readonly on: boolean };

export interface MapStore {
  getSnapshot(): MapState;
  subscribe(listener: () => void): () => void;
  dispatch(action: MapAction): void;
}

const CLOSED: MapState = {
  mapId: null,
  pick: null,
  follow: "whole",
  camera: null,
  least: ZOOM_MIN,
  draft: [],
  madeFor: null,
  setAside: [],
  discards: 0,
  saved: null,
  place: undefined,
  drag: null,
  showing: "after",
  lit: [],
  pointed: false,
  full: false,
  agentLook: null,
  agentRecord: null,
  agentPaused: false,
  agentDue: false,
  agentAway: false,
  review: null,
  carried: false,
  pointing: false,
  unpointableReason: null,
  askSeq: 0,
  shows: null,
  over: false,
  near: false,
};

const withDraft = (state: MapState, draft: MapState["draft"]): MapState =>
  draft === state.draft ? state : { ...state, draft };
const show = (state: MapState, showing: MapState["showing"]): MapState =>
  showing === state.showing ? state : { ...state, showing };
/** What you change is what you see. */
const withChange = (state: MapState, draft: MapState["draft"]): MapState =>
  withDraft(show(state, "after"), draft);

const withDrag = (state: MapState, drag: Drag | null): MapState =>
  drag === state.drag ? state : { ...state, drag };
/** The place of whoever is picked, while they can be moved. */
export const freePlace = ({ place }: MapState) => (place && !place.locked ? place : null);

/** Whether an agent must leave the map as it is: with unsaved changes, in a drag or a review, or
 * while you point. */
export const mapBusy = ({ draft, drag, review, pointing }: MapState) =>
  draft.length > 0 || drag !== null || review !== null || pointing;

/** Writes the drag into the draft, once it is known which values that takes. */
function finish(state: MapState): MapState {
  const { drag, draft } = state;
  if (!drag || (!drag.away && sameSquare(drag.from, drag.to))) return withDrag(state, null);
  if (state.place === undefined) return withDrag(state, { ...drag, dropped: true });
  const place = freePlace(state);
  const left = withDrag(state, null);
  return place ? withChange(left, moveTo(draft, place, drag.to)) : left;
}

/** Goes on with your changes only while they are sure to be to the same one. */
function readAgain(state: MapState, read: Extract<MapAction, { type: "read" }>): MapState {
  const { look, rev, isChanged, canMove } = read;
  const { draft, madeFor, pick } = state;
  const mapId = look.map.id;
  const isLeft = pick !== null && madeFor !== null && pick.key !== markKey(madeFor.mark);
  const held = isChanged && !isLeft ? madeFor : null;
  if (held && held.mapId !== mapId) return state;
  const key = held ? markKey(held.mark) : pick?.key;
  const mark = look.marks.find((each) => markKey(each) === key);
  if (!mark) return held ? state : { ...state, madeFor: null };
  const next = { ...state, madeFor: { mapId, rev, mark } };
  if (!held || !canMove || JSON.stringify(held.mark) === JSON.stringify(mark)) return next;
  const setAside = [...state.setAside, { name: held.mark.name, edits: draft }];
  // Whoever has the id now was never picked.
  const left = mapReducer(mapReducer(next, { type: "discard" }), { type: "clearPick" });
  return { ...left, setAside, madeFor: null };
}

/** With nobody picked there is nothing to follow. Only the whole map rests below half a step. */
const unfollowed = ({ follow, camera }: MapState): MapState["follow"] => {
  if (follow !== "change") return follow;
  return camera && camera.zoom < ZOOM_MIN ? "whole" : "free";
};

export function mapReducer(state: MapState, action: MapAction): MapState {
  switch (action.type) {
    case "openMap":
      return {
        ...(action.mapId === state.mapId ? state : CLOSED),
        mapId: action.mapId,
        pick: null,
        follow: action.mapId === state.mapId ? unfollowed(state) : "whole",
        draft: state.draft,
        madeFor: state.madeFor,
        setAside: state.setAside,
        discards: state.discards,
        saved: state.saved,
        place: undefined,
        drag: null,
        showing: "after",
        review: null,
        pointing: state.pointing,
        askSeq: state.askSeq,
        full: state.full && action.mapId !== null,
        agentLook: state.agentLook,
        agentRecord: state.agentRecord,
        agentPaused: state.agentPaused,
        near: state.near,
      };
    case "pick": {
      const { pick } = action;
      const isSame = pick.key === state.pick?.key && pick.mapId === state.mapId;
      if (isSame) return { ...state, pick, review: null };
      const next = mapReducer(state, { type: "openMap", mapId: pick.mapId });
      return { ...next, pick, follow: pick.mapId === state.mapId ? state.follow : next.follow };
    }
    case "clearPick":
      return {
        ...state,
        pick: null,
        follow: unfollowed(state),
        place: undefined,
        drag: null,
        showing: "after",
      };
    case "change": {
      const merged = mergeEdit(state.draft, action.ref, action.field, action.value, action.base);
      return withChange(
        state,
        action.clearFields ? dropFields(merged, action.ref, action.clearFields) : merged,
      );
    }
    case "clearField":
      return withChange(state, dropFields(state.draft, action.ref, action.fields));
    case "discard":
      return { ...state, draft: [], discards: state.discards + 1, drag: null, showing: "after" };
    case "saved":
      return {
        ...withChange(state, withoutSaved(state.draft, action.edits)),
        saved: action.saved,
      };
    case "rebase":
      return withDraft(state, rebaseEdits(state.draft, action.now, action.schemas));
    case "read":
      return readAgain(state, action);
    case "seenSetAside":
      return { ...state, setAside: [] };
    case "place": {
      // Whoever was picked before can still report.
      if (action.key !== state.pick?.key) return state;
      const next = { ...state, place: action.place };
      const { drag } = next;
      if (!drag || next.place === undefined) return next;
      const place = freePlace(next);
      if (!place) return withDrag(next, null);
      const held = { ...drag, to: nearest(place, drag.to) };
      return drag.dropped ? finish({ ...next, drag: held }) : withDrag(next, held);
    }
    case "dragStart": {
      const { key, from } = action;
      const isReady = key === state.pick?.key && (state.place === undefined || freePlace(state));
      return isReady ? withDrag(state, { key, from, to: from }) : state;
    }
    case "dragTo": {
      const { drag, place } = state;
      if (!drag || drag.dropped) return state;
      const to = place ? nearest(place, action.to) : action.to;
      return sameSquare(to, drag.to) ? state : withDrag(state, { ...drag, to, away: true });
    }
    case "dragEnd":
      return finish(state);
    case "dragCancel":
      return withDrag(state, null);
    case "nudge": {
      const { draft, showing } = state;
      const place = freePlace(state);
      if (!place || state.drag) return state;
      // From where they are seen, which is not where the changes put them on Now.
      const at = standsAt(place, showing === "now" ? [] : draft);
      const to = nearest(place, { x: at.x + action.dx, y: at.y + action.dy });
      return sameSquare(at, to) ? state : withChange(state, moveTo(draft, place, to));
    }
    case "show":
      return show(state, action.showing);
    case "light":
      return `${action.lit}` === `${state.lit}` ? state : { ...state, lit: action.lit };
    case "pointAt":
      return action.on === state.pointed ? state : { ...state, pointed: action.on };
    case "fill": {
      // Without a map there is nothing to fill it with.
      const full = action.full && state.mapId !== null;
      return full === state.full ? state : { ...state, full };
    }
    case "follow":
      if (action.follow === "change" && !state.pick && !state.review) return state;
      return state.follow === action.follow ? state : { ...state, follow: action.follow };
    case "rest": {
      // A map that is closing can still report, after another was opened.
      if (action.mapId !== state.mapId) return state;
      const { camera, least } = action;
      // Only the whole map rests that far out, however it got there.
      const isWhole = camera.zoom < ZOOM_MIN && state.follow === "free";
      const follow = isWhole ? "whole" : state.follow;
      const same = follow === state.follow && least === state.least;
      return same && sameCamera(camera, state.camera) ? state : { ...state, camera, least, follow };
    }
    case "agentLook": {
      const { agentLook } = state;
      if (action.look && agentLook && action.look.seq < agentLook.seq) return state;
      const { look, record = null } = action;
      return { ...state, agentLook: look, agentRecord: record, agentDue: false, agentAway: false };
    }
    case "pauseAgent":
      return state.agentPaused ? state : { ...state, agentPaused: true, agentDue: false };
    case "resumeAgent":
      return state.agentPaused ? { ...state, agentPaused: false } : state;
    case "goToAgent": {
      const { agentLook: look, mapId } = state;
      if (!look) return state;
      const isHere = look.mapId === mapId;
      const next = isHere ? state : mapReducer(state, { type: "openMap", mapId: look.mapId });
      const follow = action.isAsked ? unfollowed(next) : next.follow;
      return { ...next, follow, agentPaused: false, agentDue: true };
    }
    case "agentReached":
      return state.agentDue ? { ...state, agentDue: false } : state;
    case "agentAway":
      return action.on === state.agentAway ? state : { ...state, agentAway: action.on };
    case "lookAt": {
      const { mapId, key } = action;
      const next = mapId === state.mapId ? state : mapReducer(state, { type: "openMap", mapId });
      return { ...next, shows: key };
    }
    case "lookedAt":
      return state.shows === null ? state : { ...state, shows: null };
    case "openReview": {
      const { proposalId, person, bring } = action;
      if (state.mapId === null) return state;
      const away = state.review?.away;
      return { ...state, review: { proposalId, person, bring, away }, drag: null };
    }
    case "reviewStarts":
      if (!state.review) return state;
      return { ...state, review: { ...state.review, person: action.person } };
    case "reviewPerson": {
      const { person, mapId } = action;
      if (!state.review) return state;
      const review = { ...state.review, person, bring: true, stepped: true };
      if (mapId === state.mapId) return { ...state, review };
      const next = mapReducer(state, { type: "openMap", mapId });
      const mine = state.pick ?? review.away;
      const isBack = mine?.mapId === mapId;
      return {
        ...next,
        pick: isBack ? mine : null,
        follow: state.follow === "change" ? "change" : next.follow,
        review: { ...review, away: isBack ? undefined : mine },
      };
    }
    case "takeNewer": {
      const { proposalId } = action;
      return state.review
        ? { ...state, review: { ...state.review, proposalId, isNewer: true } }
        : state;
    }
    case "carry":
      return action.on === state.carried ? state : { ...state, carried: action.on };
    case "closeReview": {
      if (!state.review) return state;
      const { away } = state.review;
      const follow = state.pick ? state.follow : unfollowed(state);
      const next = { ...state, review: null, follow };
      return away ? mapReducer(next, { type: "pick", pick: { ...away, bring: true } }) : next;
    }
    case "reviewShown": {
      if (!state.review?.bring) return state;
      return { ...state, review: { ...state.review, bring: undefined } };
    }
    case "startPointing": {
      if (state.pointing || state.unpointableReason !== null) return state;
      // Someone who was dropped is only still being read.
      const drag = state.drag?.dropped ? state.drag : null;
      return { ...state, pointing: true, drag, agentDue: false };
    }
    case "stopPointing":
      return state.pointing ? { ...state, pointing: false } : state;
    case "setUnpointable": {
      const pointing = action.reason !== null ? false : state.pointing;
      return action.reason === state.unpointableReason && pointing === state.pointing
        ? state
        : { ...state, unpointableReason: action.reason, pointing };
    }
    case "includePick":
      return { ...state, askSeq: state.askSeq + 1 };
    case "over":
      return action.on === state.over ? state : { ...state, over: action.on };
    case "near":
      if (action.on === state.near && (action.on || !state.over)) return state;
      return { ...state, near: action.on, over: action.on && state.over };
  }
}

/** What Escape does next, one step for each press. Null when the panel is all that is left. */
export function escapeStep(state: MapState): MapAction | null {
  const { drag, pointing, review, full, pick } = state;
  if (drag) return { type: "dragCancel" };
  if (pointing) return { type: "stopPointing" };
  if (review) return { type: "closeReview" };
  if (full) return { type: "fill", full: false };
  return pick && { type: "clearPick" };
}

export function createMapStore(): MapStore {
  let state = CLOSED;
  const listeners = new Set<() => void>();
  return {
    getSnapshot: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispatch(action) {
      const next = mapReducer(state, action);
      // Some are asked for on every frame, and mostly change nothing.
      if (next === state) return;
      state = next;
      for (const listener of listeners) listener();
    },
  };
}

/** One part of the state. Only a change to that part draws again. */
export const useMapState = <T>(store: MapStore, part: (state: MapState) => T): T =>
  useSyncExternalStore(store.subscribe, () => part(store.getSnapshot()));
