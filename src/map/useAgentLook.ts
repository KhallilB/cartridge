import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import type { MapLook } from "./look";
import type { MapStore } from "./mapStore";
import { placeOf } from "./placeOf";

export interface AgentLookOptions {
  readonly client: StudioClient;
  /** Undefined until the project is there. */
  readonly projectId: string | undefined;
  readonly headRev: number;
  readonly hasMaps: boolean;
  readonly focus: AgentFocus | null;
  readonly store: MapStore;
  /** What is on the map on screen, for as long as it is there. */
  readonly openLook: RefObject<MapLook | null>;
}

/** Finds where the agent looks, and tells the map. */
export function useAgentLook(options: AgentLookOptions): void {
  const latest = useRef(options);
  useLayoutEffect(() => {
    latest.current = options;
  });
  const { client, projectId, hasMaps, store } = options;
  const seq = options.focus?.seq ?? 0;
  useEffect(() => {
    const { headRev, openLook, focus } = latest.current;
    if (!focus || projectId === undefined || !hasMaps) return;
    let isLatest = true;
    void placeOf(client, projectId, headRev, focus, openLook.current).then((place) => {
      if (isLatest) store.dispatch({ type: "agentLook", look: place && { ...place, seq } });
    });
    return () => {
      isLatest = false;
    };
  }, [client, projectId, hasMaps, store, seq]);
}
