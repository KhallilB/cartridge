import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import type { AgentFocus } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import type { StudioEvent } from "../ipc/types";
import type { WorkspaceLayout } from "../shell/useWorkspaceLayout";
import type { StudioState } from "../state/studioStore";
import type { MapLook } from "./look";
import type { AgentLook, MapStore } from "./mapStore";
import { placeOf } from "./placeOf";

export interface AgentLookOptions {
  readonly client: StudioClient;
  /** Undefined until the project is there. */
  readonly projectId: string | undefined;
  readonly headRev: number;
  readonly hasMaps: boolean;
  readonly state: Pick<
    StudioState,
    "agentFocus" | "agentPane" | "followAgent" | "selection" | "activity"
  >;
  readonly store: MapStore;
  readonly layout: Pick<WorkspaceLayout, "wide" | "tool" | "drawerOpen" | "openTool">;
  readonly isMapShown: boolean;
  /** What is on the map on screen, for as long as it is there. */
  readonly openLook: RefObject<MapLook | null>;
  /** Asked again right before anything moves. */
  readonly canFollow: () => boolean;
  /** Opens what isn't on a map. */
  readonly onRecord: (focus: AgentFocus) => void;
}

const lastPrompt = (activity: readonly StudioEvent[]) =>
  activity.reduce((last, { kind, seq }) => (kind === "agent.prompt" ? seq : last), 0);

/** Finds where the agent looks, tells the map, and goes there while the agent is followed. */
export function useAgentLook(options: AgentLookOptions): void {
  const latest = useRef(options);
  useLayoutEffect(() => {
    latest.current = options;
  });
  const { client, projectId, hasMaps, state, store } = options;
  const found = useRef<{ readonly focus: AgentFocus; readonly look: AgentLook | null }>(null);
  /** Set while a pointer rests on the map, which must not move under it. */
  const waits = useRef<(() => boolean) | null>(null);

  /** Tells later whether you went somewhere yourself since now. Then the agent stays behind. */
  const watchYou = () => {
    const { layout, state } = latest.current;
    const { mapId } = store.getSnapshot();
    return () => {
      const { layout: now, state: is } = latest.current;
      const isClosed = layout.drawerOpen && !now.drawerOpen;
      const isOther = now.tool !== layout.tool || (now.drawerOpen && !layout.drawerOpen);
      return (
        isClosed ||
        (isOther && now.tool !== is.agentPane?.tool) ||
        (mapId !== null && store.getSnapshot().mapId !== mapId) ||
        is.selection !== state.selection
      );
    };
  };
  const go = (hasMoved: () => boolean) => {
    const { state, layout, isMapShown, canFollow, onRecord } = latest.current;
    const at = found.current;
    waits.current = null;
    // Where the agent went after that comes first.
    if (!at || !state.followAgent || (state.agentPane?.seq ?? 0) > at.focus.seq) return;
    if (hasMoved() || !canFollow()) return;
    if (!at.look) return onRecord(at.focus);
    const map = store.getSnapshot();
    if (isMapShown && map.over) {
      waits.current = hasMoved;
      return;
    }
    // On a narrow window the map would cover the conversation being followed.
    if (!isMapShown && !layout.wide) return;
    // Another map would lose who you picked.
    if (!map.pick || map.mapId === at.look.mapId) store.dispatch({ type: "goToAgent" });
    if (!isMapShown) layout.openTool("map");
  };

  const seq = state.agentFocus?.seq ?? 0;
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each time the agent points.
  useEffect(() => {
    const { headRev, openLook, state } = latest.current;
    const focus = state.agentFocus;
    found.current = null;
    waits.current = null;
    if (!focus || projectId === undefined) return;
    const hasMoved = watchYou();
    const arrive = (place: Omit<AgentLook, "seq"> | null) => {
      const look = place && { ...place, seq };
      found.current = { focus, look };
      store.dispatch({ type: "agentLook", look });
      go(hasMoved);
    };
    if (!hasMaps) return arrive(null);
    let isLatest = true;
    void placeOf(client, projectId, headRev, focus, openLook.current).then(
      (place) => isLatest && arrive(place),
    );
    return () => {
      isLatest = false;
    };
  }, [client, projectId, hasMaps, store, seq]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: only when it is turned on.
  useEffect(() => {
    if (!state.followAgent) return;
    store.dispatch({ type: "resumeAgent" });
    go(watchYou());
  }, [state.followAgent, store]);

  const prompt = lastPrompt(state.activity);
  useEffect(() => {
    if (prompt > 0) store.dispatch({ type: "resumeAgent" });
  }, [prompt, store]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `go` reads the latest of everything.
  useEffect(
    () =>
      store.subscribe(() => {
        const hasMoved = waits.current;
        if (!hasMoved || store.getSnapshot().over) return;
        waits.current = null;
        // The map can be closing, which is only known once that is drawn.
        setTimeout(() => go(hasMoved));
      }),
    [store],
  );
}
