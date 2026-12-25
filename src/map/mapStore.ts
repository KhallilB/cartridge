import type { RecordEdit } from "../approvals/model";
import type { FieldValue } from "../inspector/model";
import type { PreviewRecord, RecordRef } from "../outcome/model";
import { type Camera, ZOOM_MIN, sameCamera } from "./camera";
import { mergeEdit, rebaseEdits, withoutSaved } from "./draftEdits";
import { type Place, moveTo, nearest, sameSquare, standsAt } from "./place";

/** Someone or something on a map. `key` is its `markKey`. */
export interface Pick {
  readonly mapId: string;
  readonly key: string;
  /** Until they are on screen, when picked somewhere else than on the map. */
  readonly bring?: boolean;
}

export interface MapState {
  readonly mapId: string | null;
  /** Always on the open map. Only you change it. */
  readonly pick: Pick | null;
  /** "whole" keeps the whole map in view. Moving or zooming by hand makes it "free". */
  readonly follow: "whole" | "free";
  /** Where the camera rests, or is on its way to rest. Never a passing position. */
  readonly camera: Camera | null;
  /** The smallest zoom it can rest at here. */
  readonly least: number;
  /** Your unsaved changes. They outlast a new version and the map itself. */
  readonly draft: readonly RecordEdit[];
  /** How often they were discarded, which half-typed text goes by. */
  readonly discards: number;
  /** Whoever was saved last, and as which version. */
  readonly saved: { readonly key: string; readonly as: number } | null;
  /** Of whoever is picked. Undefined until it is read, and null when they can't be moved. */
  readonly place: Place | null | undefined;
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
    }
  | { readonly type: "discard" }
  | {
      readonly type: "saved";
      readonly edits: readonly RecordEdit[];
      readonly saved: NonNullable<MapState["saved"]>;
    }
  /** A newer version was read, which may already have some of the changes. */
  | { readonly type: "rebase"; readonly now: readonly PreviewRecord[] }
  | { readonly type: "place"; readonly key: string; readonly place: MapState["place"] }
  | { readonly type: "nudge"; readonly dx: number; readonly dy: number }
  | { readonly type: "follow"; readonly follow: MapState["follow"] }
  | {
      readonly type: "rest";
      readonly mapId: string;
      readonly camera: Camera;
      readonly least: number;
    };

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
  discards: 0,
  saved: null,
  place: undefined,
};

const withDraft = (state: MapState, draft: MapState["draft"]): MapState =>
  draft === state.draft ? state : { ...state, draft };

/** The place of whoever is picked, while they can be moved. */
export const freePlace = ({ place }: MapState) => (place && !place.locked ? place : null);

export function mapReducer(state: MapState, action: MapAction): MapState {
  switch (action.type) {
    case "openMap":
      return {
        ...(action.mapId === state.mapId ? state : CLOSED),
        mapId: action.mapId,
        pick: null,
        draft: state.draft,
        discards: state.discards,
        saved: state.saved,
        place: undefined,
      };
    case "pick": {
      const { pick } = action;
      const isSame = pick.key === state.pick?.key && pick.mapId === state.mapId;
      if (isSame) return { ...state, pick };
      return { ...mapReducer(state, { type: "openMap", mapId: pick.mapId }), pick };
    }
    case "clearPick":
      return { ...state, pick: null, place: undefined };
    case "change":
      return withDraft(
        state,
        mergeEdit(state.draft, action.ref, action.field, action.value, action.base),
      );
    case "discard":
      return { ...state, draft: [], discards: state.discards + 1 };
    case "saved":
      return {
        ...withDraft(state, withoutSaved(state.draft, action.edits)),
        saved: action.saved,
      };
    case "rebase":
      return withDraft(state, rebaseEdits(state.draft, action.now));
    case "place": {
      // Whoever was picked before can still report.
      if (action.key !== state.pick?.key) return state;
      return { ...state, place: action.place };
    }
    case "nudge": {
      const { draft } = state;
      const place = freePlace(state);
      if (!place) return state;
      const at = standsAt(place, draft);
      const to = nearest(place, { x: at.x + action.dx, y: at.y + action.dy });
      return sameSquare(at, to) ? state : withDraft(state, moveTo(draft, place, to));
    }
    case "follow":
      return state.follow === action.follow ? state : { ...state, follow: action.follow };
    case "rest": {
      // A map that is closing can still report, after another was opened.
      if (action.mapId !== state.mapId) return state;
      const { camera, least } = action;
      // Only the whole map rests that far out, however it got there.
      const follow = camera.zoom < ZOOM_MIN ? "whole" : state.follow;
      const same = follow === state.follow && least === state.least;
      return same && sameCamera(camera, state.camera) ? state : { ...state, camera, least, follow };
    }
  }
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
      state = mapReducer(state, action);
      for (const listener of listeners) listener();
    },
  };
}
