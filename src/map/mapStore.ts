/** Someone or something on a map. `key` is its `markKey`. */
export interface Pick {
  readonly mapId: string;
  readonly key: string;
}

export interface MapState {
  readonly mapId: string | null;
  readonly scale: number;
  /** Always on the open map. Only you change it. */
  readonly pick: Pick | null;
}

export type MapAction =
  | { readonly type: "openMap"; readonly mapId: string | null }
  | { readonly type: "pick"; readonly pick: Pick }
  | { readonly type: "clearPick" }
  | { readonly type: "zoom"; readonly by: 1 | -1 };

export interface MapStore {
  getSnapshot(): MapState;
  subscribe(listener: () => void): () => void;
  dispatch(action: MapAction): void;
}

export const MIN_SCALE = 1;
export const MAX_SCALE = 4;

export function mapReducer(state: MapState, action: MapAction): MapState {
  switch (action.type) {
    case "openMap":
      return { ...state, mapId: action.mapId, pick: null };
    case "pick":
      return { ...state, mapId: action.pick.mapId, pick: action.pick };
    case "clearPick":
      return { ...state, pick: null };
    case "zoom":
      return {
        ...state,
        scale: Math.min(MAX_SCALE, Math.max(MIN_SCALE, state.scale + action.by)),
      };
  }
}

export function createMapStore(): MapStore {
  let state: MapState = { mapId: null, scale: 2, pick: null };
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
