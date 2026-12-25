import { type Camera, ZOOM_MIN, sameCamera } from "./camera";

/** Someone or something on a map. `key` is its `markKey`. */
export interface Pick {
  readonly mapId: string;
  readonly key: string;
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
}

export type MapAction =
  | { readonly type: "openMap"; readonly mapId: string | null }
  | { readonly type: "pick"; readonly pick: Pick }
  | { readonly type: "clearPick" }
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
};

export function mapReducer(state: MapState, action: MapAction): MapState {
  switch (action.type) {
    case "openMap":
      return {
        ...(action.mapId === state.mapId ? state : CLOSED),
        mapId: action.mapId,
        pick: null,
      };
    case "pick": {
      const { pick } = action;
      return { ...mapReducer(state, { type: "openMap", mapId: pick.mapId }), pick };
    }
    case "clearPick":
      return { ...state, pick: null };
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
