import { Toast, createToastManager } from "@kb.ui/react";
import { isTauri } from "@tauri-apps/api/core";
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { createAdjustmentStore, unsavedAdjustments } from "./approvals/adjustments";
import { countWaiting } from "./approvals/model";
import { ReviewedOnMap } from "./approvals/reviewedOnMap";
import { useHeldSuggestions } from "./approvals/useHeldSuggestions";
import { AgentChatPane } from "./chat/AgentChatPane";
import { AgentsDialog } from "./chat/AgentsDialog";
import type { ChatLinks } from "./chat/ChatProposalCard";
import { chooseFirstReady, shareChecks } from "./chat/agents";
import { createDraftStore, mapPoints } from "./chat/draft";
import { buildChatTimeline } from "./chat/model";
import { EmulatorPane } from "./emulator/EmulatorPane";
import { LookInside } from "./emulator/LookInside";
import { recordsRead } from "./emulator/controller/agentWork";
import { rowStart } from "./hex/hexModel";
import { DiscardEditsDialog } from "./inspector/DiscardEditsDialog";
import { SelectedRecord } from "./inspector/SelectedRecord";
import type { Changes } from "./inspector/movedRecords";
import type { MadeSuggestion, OnSending } from "./inspector/useSuggest";
import { useUnsavedEdits } from "./inspector/useUnsavedEdits";
import {
  PREVIEW_PROJECT_ID,
  type StudioClient,
  createPreviewStudioClient,
  createTauriStudioClient,
} from "./ipc/client";
import type { AgentStatus, ProposalSummary, WorkspaceMap, WorkspacePoint } from "./ipc/types";
import { LibraryHome } from "./library/LibraryHome";
import { NewProjectDialog } from "./library/NewProjectFlow";
import { ProjectLibraryDialog } from "./library/ProjectLibraryDialog";
import { syncWorkspaceState } from "./library/libraryApi";
import { MapViewer, type MapViewerProps } from "./map/MapViewer";
import { lostOnApprove } from "./map/draftEdits";
import { type MapLook, markKey, refKey } from "./map/look";
import { type MapStore, createMapStore, mapBusy, useMapState } from "./map/mapStore";
import { useAgentLook } from "./map/useAgentLook";
import { usePointerNear } from "./map/usePointerNear";
import { whoCanMove } from "./map/whoCanMove";
import type { RecordRef } from "./outcome/model";
import { type ShownRecords, ShownRecordsContext, createShownRecords } from "./outcome/shownRecords";
import { useExportPatch } from "./project/ExportPatchButton";
import type { PickPatchDestination } from "./project/exportPatch";
import type { PickRom } from "./project/openProject";
import { CommandPalette } from "./shell/CommandPalette";
import { ToolPanels, useToolViews } from "./shell/ToolPanels";
import { WorkbenchShell } from "./shell/WorkbenchShell";
import { PANE_NAMES } from "./shell/agentPane";
import { createFill, useFillRoom } from "./shell/fill";
import { isDialogOpen, useShortcuts } from "./shell/useShortcuts";
import { isKeyboardInDrawer, railButtonId, useWorkspaceLayout } from "./shell/useWorkspaceLayout";
import "./ui/tokens.css";
import "./shell/workbench.css";
import { type EntitySelection, createStudioStore, isAnswering } from "./state/studioStore";
import { SlimAlert } from "./ui/SlimAlert";
import { readSchemeOverride } from "./ui/schemePicker/SchemePicker";
import { DEFAULT_SCHEME_ID, type SchemeId } from "./ui/schemes";

export const APP_TITLE = "Cartridge";

type Overlay = "palette" | "open" | "new" | "agents" | "inside" | null;

const NO_PROPOSALS: readonly ProposalSummary[] = [];

export interface AppProps {
  readonly client?: StudioClient;
  readonly initialProjectId?: string;
  readonly pickRom?: PickRom;
  readonly pickPatchDestination?: PickPatchDestination;
}

/** In a browser, `?game=harbour` or `?game=unknown` opens another made-up game. */
const openPreview = () =>
  createPreviewStudioClient(new URLSearchParams(window.location.search).get("game"));

/** What every part of the app shares. */
const AppContext = (p: {
  readonly toasts: ReturnType<typeof createToastManager>;
  readonly reviewed: string | null;
  readonly children: ReactNode;
}) => (
  <Toast.Provider toastManager={p.toasts} timeout={2000} limit={3}>
    <ReviewedOnMap.Provider value={p.reviewed}>{p.children}</ReviewedOnMap.Provider>
  </Toast.Provider>
);

/** The map, which tells the chat what is changed on it. */
const TellingMap = ({ shown, ...map }: MapViewerProps & { readonly shown: ShownRecords }) => (
  <ShownRecordsContext value={shown}>
    <MapViewer {...map} />
  </ShownRecordsContext>
);

export function App({
  client: injectedClient,
  initialProjectId,
  pickRom,
  pickPatchDestination,
}: AppProps) {
  const client = useMemo<StudioClient>(
    () => injectedClient ?? (isTauri() ? createTauriStudioClient() : openPreview()),
    [injectedClient],
  );
  const canOpen = client.mode === "tauri";
  const cliAgents = useMemo(() => client.cliAgents && shareChecks(client.cliAgents), [client]);
  const [targetProjectId, setTargetProjectId] = useState<string | null>(
    () => initialProjectId ?? (client.mode === "preview" ? PREVIEW_PROJECT_ID : null),
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: another project starts empty.
  const message = useMemo(createDraftStore, [targetProjectId]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another project starts empty.
  const adjustments = useMemo(createAdjustmentStore, [targetProjectId]);
  const { guards: edits, question: discardQuestion } = useUnsavedEdits(
    () => unsavedAdjustments(adjustments, ready?.proposals ?? [], headRev),
    (after) => lostOnApprove(heldMap.store.getSnapshot().draft, after, ready?.schemas ?? []),
    (next) => {
      const { madeFor } = heldMap.store.getSnapshot();
      return whoCanMove(madeFor, next, headRev, ready?.proposals ?? [], changes);
    },
  );
  /** Every one that was sent, as any of them can be approved. */
  const [changes, setChanges] = useState<Changes>(new Map());
  // Read through a ref, as a new `canFollow` would start the studio store again.
  const [shownOnMap] = useState(createShownRecords);
  const latestAdjustments = useRef(adjustments);
  useEffect(() => {
    latestAdjustments.current = adjustments;
  }, [adjustments]);
  /** Whether an agent may move the drawer now. */
  const canFollow = useCallback(() => {
    if (edits.isAsking() || latestAdjustments.current.deciding()) return false;
    const map = mapStore.current?.getSnapshot();
    if (map && (mapBusy(map) || (map.agentPaused && isMapOpen.current))) return false;
    return !edits.hasPanelEdits() && !isKeyboardInDrawer();
  }, [edits]);
  const store = useMemo(() => createStudioStore(client, { canFollow }), [client, canFollow]);
  const toastManager = useMemo(() => createToastManager(), []);
  const state = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
  const mapStore = useRef<MapStore | null>(null);
  /** Whether the map is on screen. Moving it by hand holds off the agent only while it is. */
  const isMapOpen = useRef(false);
  const openLook = useRef<MapLook | null>(null);
  const [fill] = useState(createFill);
  const layout = useWorkspaceLayout((tool, run, focusAfter) => {
    if (tool !== "map") return run();
    edits.map.onLeave(() => {
      mapStore.current?.dispatch({ type: "discard" });
      run();
    }, focusAfter);
  });
  const { wide } = layout;
  const [overlay, setOverlay] = useState<Overlay>(null);
  const [atLibrary, setAtLibrary] = useState(false);
  const [loadedRev, setLoadedRev] = useState<number | null>(null);
  const [agentStatus, setAgentStatus] = useState<AgentStatus | null>(null);
  const [isLooking, setIsLooking] = useState(false);
  // Setting something up meanwhile ends the wait.
  const isChecking = isLooking && agentStatus?.configured === false;
  const [picked, setPicked] = useState<{ projectId: string; scheme: SchemeId } | null>(null);
  const reloadRef = useRef<(() => Promise<void>) | null>(null);
  const stepBackRef = useRef<(() => boolean) | null>(null);
  const centreRef = useRef<HTMLDivElement>(null);
  const leavingWelcome = useRef(false);
  const discardFocus = useMemo(
    () => ({
      get current() {
        return document.getElementById(railButtonId("entities"));
      },
    }),
    [],
  );

  const connected = state.connection.status === "ready" ? state.connection : null;
  const project = connected?.project.project;
  const projectId = project?.id;
  const headRev = project?.head_rev ?? 0;
  const [views, setViews] = useToolViews(projectId);
  const [heldMap, setHeldMap] = useState(() => ({ projectId, store: createMapStore() }));
  // Another project starts on its own first map.
  if (heldMap.projectId !== projectId) setHeldMap({ projectId, store: createMapStore() });
  mapStore.current = heldMap.store;
  const reviewed = useMapState(heldMap.store, (map) => map.review?.proposalId ?? null);
  const proposals = useHeldSuggestions(connected?.proposals ?? NO_PROPOSALS, adjustments, headRev, {
    id: reviewed,
    isChanging: () => heldMap.store.getSnapshot().carried,
    onNewer: (proposalId) => heldMap.store.dispatch({ type: "takeNewer", proposalId }),
  });
  const ready = useMemo(() => connected && { ...connected, proposals }, [connected, proposals]);
  const scheme = useMemo(() => {
    if (!projectId) return DEFAULT_SCHEME_ID;
    if (picked?.projectId === projectId) return picked.scheme;
    return readSchemeOverride(projectId) ?? DEFAULT_SCHEME_ID;
  }, [picked, projectId]);

  const notify = useCallback(
    (notice: { title: string; description: string; type: "success" | "error" | "info" }) => {
      toastManager.add(notice);
    },
    [toastManager],
  );
  const closeOverlay = useCallback(() => setOverlay(null), []);

  useEffect(() => {
    if (!targetProjectId) return;
    void store.connect(targetProjectId);
    return () => store.disconnect();
  }, [store, targetProjectId]);

  const { selection } = state;
  const activePane = atLibrary ? "library" : layout.drawerOpen ? PANE_NAMES[layout.tool] : "chat";
  const hasMaps = ready?.project.capabilities.some((c) => c.kind === "map_view" && c.available);
  const openMapId = useMapState(heldMap.store, (map) => map.mapId);
  const mapPick = useMapState(heldMap.store, (map) => map.pick);
  const isMapDragging = useMapState(heldMap.store, (map) => map.drag !== null || map.carried);
  const activePoints = useSyncExternalStore(message.subscribe, message.points, message.points);
  const [lastMapLook, setLastMapLook] = useState<{
    readonly projectId: string | undefined;
    readonly look: MapLook | null;
  }>({ projectId: undefined, look: null });
  const onMapLook = useCallback(
    (look: MapLook) => {
      setLastMapLook((prev) =>
        prev.projectId === projectId && prev.look === look ? prev : { projectId, look },
      );
    },
    [projectId],
  );
  const workspaceMap = useMemo<WorkspaceMap | null>(() => {
    if (!hasMaps) return null;
    const mapId = openMapId ?? activePoints[0]?.mapId ?? null;
    if (mapId === null) return null;
    const look =
      lastMapLook.projectId === projectId && lastMapLook.look?.map.id === mapId
        ? lastMapLook.look
        : null;
    const name =
      look?.name.trim() || activePoints.find((p) => p.mapId === mapId)?.mapName.trim() || mapId;
    const pickedMark =
      mapPick && mapPick.mapId === mapId
        ? look?.marks.find((mark) => markKey(mark) === mapPick.key)
        : undefined;
    const picked = pickedMark?.record
      ? { schema_id: pickedMark.record.schema_id, entity_id: pickedMark.record.id }
      : null;
    const pts = activePoints.map(
      (pt): WorkspacePoint => ({
        n: pt.n,
        map_id: pt.mapId,
        x: pt.at.x,
        y: pt.at.y,
        ...(pt.to ? { to: [pt.to.x, pt.to.y] as const } : {}),
        ...(pt.record
          ? { entity: { schema_id: pt.record.schema_id, entity_id: pt.record.id } }
          : {}),
      }),
    );
    return { map_id: mapId, name, picked, points: pts };
  }, [hasMaps, openMapId, activePoints, lastMapLook, projectId, mapPick]);
  const [jumpedRecord, setJumpedRecord] = useState<RecordRef | null>(null);
  const lastSynced = useRef<{ readonly client: StudioClient; readonly json: string } | null>(null);
  /** Tells MCP clients what is open here. */
  const syncWorkspace = useCallback(
    (activeProjectId: string | null) => {
      if (client.mode !== "tauri") return;
      const isCurrent = activeProjectId !== null && activeProjectId === projectId;
      const current = isCurrent
        ? jumpedRecord
          ? { schemaId: jumpedRecord.schema_id, entityId: jumpedRecord.id }
          : selection
        : null;
      const payload = {
        active_project_id: activeProjectId,
        active_pane: activePane,
        selected_entity: current && { schema_id: current.schemaId, entity_id: current.entityId },
        map: isCurrent ? workspaceMap : null,
        emulator_status: null,
        human_takeover: false,
      };
      const json = JSON.stringify(payload);
      if (lastSynced.current?.client === client && lastSynced.current.json === json) return;
      lastSynced.current = { client, json };
      void syncWorkspaceState(client, payload).catch(() => {});
    },
    [activePane, client, jumpedRecord, projectId, selection, workspaceMap],
  );
  useEffect(() => {
    if (targetProjectId && !isMapDragging) syncWorkspace(targetProjectId);
  }, [syncWorkspace, targetProjectId, isMapDragging]);

  const { agent } = client;
  const isSetUp = agent !== undefined && agentStatus?.configured === true;
  const points = useMemo(() => mapPoints(message, { isLoose: !isSetUp }), [message, isSetUp]);
  const isReady = ready !== null;
  useEffect(() => {
    if (!agent || !isReady) return;
    let active = true;
    const show = (status: AgentStatus | null) => active && status && setAgentStatus(status);
    // Unreadable settings leave the status unknown; opening Agent settings is where they get fixed.
    agent
      .status()
      .then(async (status) => {
        show(status);
        const isFirstUse = !status.configured && cliAgents !== undefined;
        if (active) setIsLooking(isFirstUse);
        if (isFirstUse) show(await chooseFirstReady(cliAgents, () => active));
      })
      .catch(() => {})
      .finally(() => active && setIsLooking(false));
    return () => {
      active = false;
      setIsLooking(false);
    };
  }, [agent, cliAgents, isReady]);

  // Reopening the same project leaves the connect effect idle, so resync it explicitly.
  const showProject = (id: string) => {
    setAtLibrary(false);
    if (id === targetProjectId) void store.reconnect();
    else edits.leaveProject(() => setTargetProjectId(id));
  };

  const openFromLibrary = (id: string) => {
    leavingWelcome.current = true;
    showProject(id);
  };
  const closeDeleted = (id: string) => {
    if (id !== targetProjectId) return;
    setTargetProjectId(null);
    syncWorkspace(null);
    closeOverlay();
  };

  // The library hides with the pressed button in it, which would drop keyboard focus.
  useEffect(() => {
    const arrived = projectId && projectId === targetProjectId && !atLibrary;
    if (!arrived || !leavingWelcome.current) return;
    leavingWelcome.current = false;
    const field = centreRef.current?.querySelector<HTMLElement>("textarea:not(:disabled)");
    (field ?? centreRef.current?.querySelector("main"))?.focus();
  }, [projectId, targetProjectId, atLibrary]);

  const leaveLibrary = () => {
    leavingWelcome.current = true;
    setAtLibrary(false);
  };

  const exportPatchAction = useExportPatch({
    client,
    project: ready?.project ?? null,
    toasts: toastManager,
    pickDestination: pickPatchDestination,
  });

  const { openTool } = layout;
  const { agentPane, agentWants } = state;
  const isPointed = useMapState(heldMap.store, (map) => map.near && agentWants !== null);
  const isOnMap = layout.drawerOpen && layout.tool === "map";
  const followedPane = useRef(agentPane);
  useEffect(() => {
    // The panel stays under a pointer until that leaves it.
    if (isPointed && isOnMap) return;
    const isNew = agentPane !== followedPane.current;
    followedPane.current = agentPane;
    // On a narrow window this would cover the conversation being followed.
    if (!isNew || !agentPane || !wide || !canFollow()) return;
    // You left the map meanwhile, or this is from before your message or what it points to now.
    if (isPointed || agentPane !== agentWants) return;
    // You had closed the map after moving it.
    if (agentPane.tool === "map") heldMap.store.dispatch({ type: "resumeAgent" });
    openTool(agentPane.tool);
  }, [agentPane, agentWants, isPointed, isOnMap, heldMap, wide, openTool, canFollow]);

  const isJumpedRef = useRef(false);
  const [jumpReset, setJumpReset] = useState(0);
  const handleJumpedChange = useCallback((target: RecordRef | null) => {
    isJumpedRef.current = target !== null;
    setJumpedRecord(target);
  }, []);

  const [suggested, setSuggested] = useState<MadeSuggestion | null>(null);
  const onSending = useCallback<OnSending>(
    (requestId, change) => setChanges((prev) => new Map([...prev, [requestId, change]])),
    [],
  );
  const onSuggested = useCallback(
    (made: MadeSuggestion) => {
      setSuggested(made);
      void store.refresh();
    },
    [store],
  );

  const openEntity = useCallback(
    (selection: EntitySelection, onShow?: () => void) => {
      const show = () => {
        store.selectEntity(selection);
        if (isJumpedRef.current) setJumpReset((n) => n + 1);
        openTool("entities", { focus: true, onShow });
      };
      const { selection: now } = store.getSnapshot();
      const same =
        now?.schemaId === selection.schemaId &&
        now.entityId === selection.entityId &&
        !isJumpedRef.current;
      if (same) show();
      else edits.openRecord(show);
    },
    [edits, openTool, store],
  );
  const openBytes = useCallback(
    (offset: number, bytesRev: number | null = null) => {
      setViews(() => ({ offset: rowStart(offset), bytesRev }));
      openTool("bytes", { focus: true });
    },
    [openTool, setViews],
  );
  const openChanges = useCallback(
    (fromRev: number, toRev: number) => {
      setViews(() => ({ comparison: { fromRev, pinnedTo: toRev, pages: [0], pagedTo: toRev } }));
      openTool("changes", { focus: true });
    },
    [openTool, setViews],
  );
  const goToMap = useCallback(
    (mapId: string, act: (map: MapStore) => void) => {
      const map = heldMap.store;
      const show = () => {
        act(map);
        openTool("map", { focus: true });
      };
      if (map.getSnapshot().mapId === mapId) return show();
      // Only another map loses the changes on this one.
      edits.map.onLeave(() => {
        map.dispatch({ type: "discard" });
        show();
      });
    },
    [edits, heldMap, openTool],
  );
  const openOnMap = useCallback(
    (mapId: string, record: RecordRef) =>
      goToMap(mapId, (map) => map.dispatch({ type: "lookAt", mapId, key: refKey(record) })),
    [goToMap],
  );
  const reviewOnMap = useCallback(
    (proposalId: string, mapId: string) =>
      goToMap(mapId, (map) => {
        if (map.getSnapshot().mapId !== mapId) map.dispatch({ type: "openMap", mapId });
        map.dispatch({ type: "openReview", proposalId, bring: true });
      }),
    [goToMap],
  );
  const links = useMemo<ChatLinks>(
    () => ({
      openEntity,
      openBytes,
      openChanges,
      ...(hasMaps && { openOnMap, showOnMap: reviewOnMap }),
    }),
    [openBytes, openChanges, openEntity, openOnMap, reviewOnMap, hasMaps],
  );

  const openAgents = () => {
    // Setup is where unreadable settings get repaired, so open it either way.
    void agent
      ?.status()
      .then(setAgentStatus, () => {})
      .finally(() => setOverlay("agents"));
    if (!agent) setOverlay("agents");
  };
  const hasAgents = agent !== undefined || client.mcp !== undefined;
  const libraryActions = {
    client,
    onDeleted: closeDeleted,
    onNewProject: () => setOverlay("new"),
  };

  const can = (kind: string) =>
    ready?.project.capabilities.some((c) => c.kind === kind && c.available) === true;
  const canPlay = can("playtest");
  const showLibrary = atLibrary || (canOpen && !ready && state.connection.status !== "loading");
  const isMapShown = can("map_view") && layout.drawerOpen && layout.tool === "map" && !showLibrary;
  isMapOpen.current = isMapShown;
  // In a narrow window the panel lies over the chat, so closing it is the way to ask about the map.
  const isAtMap = layout.tool === "map" && (layout.drawerOpen || !layout.wide);
  usePointerNear(heldMap.store, isMapShown);
  const recordToFollow = useAgentLook({
    client,
    projectId,
    headRev,
    hasMaps: hasMaps === true,
    state,
    store: heldMap.store,
    layout,
    isMapShown,
    openLook,
    canFollow,
    onRecord: (focus) => {
      store.selectForAgent(focus);
      if (wide) openTool("entities");
    },
  });
  const canFill = useFillRoom(fill) && isMapShown;
  const isFull = useMapState(heldMap.store, (map) => map.full) && canFill;
  const leaveFull = () => heldMap.store.dispatch({ type: "fill", full: false });
  // Closing the map, opening something else in its place or too small a window ends it for good.
  useLayoutEffect(() => {
    if (!canFill) heldMap.store.dispatch({ type: "fill", full: false });
  }, [canFill, heldMap]);
  // Nothing else could approve it while its other cards are folded.
  useLayoutEffect(() => {
    if (isMapShown) return;
    heldMap.store.dispatch({ type: "closeReview" });
    heldMap.store.dispatch({ type: "stopPointing" });
  }, [isMapShown, heldMap]);
  const isPointing = useMapState(heldMap.store, (map) => map.pointing);
  const mapOffReason = useMapState(heldMap.store, (map) => map.unpointableReason);
  const isBoxShown = (wide || isFull) && !showLibrary;
  const point = {
    isOn: isPointing,
    offReason: isMapShown ? (mapOffReason ?? undefined) : undefined,
    onChange: (on: boolean) => {
      const start = () => heldMap.store.dispatch({ type: "startPointing" });
      if (on) openTool("map", { focus: true, onShow: start });
      else heldMap.store.dispatch({ type: "stopPointing" });
    },
  };
  const focusBoxWhenShown = useRef(false);
  const isBoxVisible = (isBoxShown || !layout.drawerOpen) && !showLibrary;
  useEffect(() => {
    if (!focusBoxWhenShown.current) return;
    if (isBoxVisible) {
      focusBoxWhenShown.current = false;
      message.box.current?.focus();
    } else if (!discardQuestion.open) {
      focusBoxWhenShown.current = false;
    }
  }, [isBoxVisible, discardQuestion.open, message]);
  const toMessage = () => {
    point.onChange(false);
    // Closing the panel over the message gives it the keyboard, unless it has to ask first.
    if (isBoxShown) message.box.current?.focus();
    else {
      focusBoxWhenShown.current = true;
      layout.closeDrawer();
    }
  };
  const revealMessageForMenu = () => {
    point.onChange(false);
    // When already in view, MapContextMenu's finalFocus focuses the box after the menu closes.
    if (!isBoxShown) {
      focusBoxWhenShown.current = true;
      layout.closeDrawer();
    }
  };
  const showGame = () => {
    layout.openDock();
    // In a narrow window the game takes the map's place, which can ask first.
    if (layout.wide) leaveFull();
  };
  const shown = isFull ? { ...layout, toggleDock: showGame } : layout;
  // Leaving the map has asked about its changes already, and those in Records stay there.
  const showOnMap = (mapId: string, record: RecordRef) => {
    heldMap.store.dispatch({ type: "pick", pick: { mapId, key: refKey(record), bring: true } });
    openTool("map", { focus: true });
  };
  const loadLatest = async () => {
    showGame();
    await reloadRef.current?.();
  };

  /** Opens what the agent last showed off the map, once you agree to leave the map. */
  const openForAgent = (onShow: () => void) => {
    const { agentWants: pane } = state;
    const record = pane ? pane.record : heldMap.store.getSnapshot().agentRecord;
    if (record) {
      const { schemaId, entityId } = record;
      openEntity({ schemaId, entityId, label: null }, onShow);
    } else if (pane) openTool(pane.tool, { focus: true, onShow });
  };

  const toggleFollow = () => {
    const enabled = !state.followAgent;
    const { selection } = state;
    const focus = recordToFollow();
    const moves =
      enabled &&
      focus &&
      (selection?.schemaId !== focus.schemaId || selection.entityId !== focus.entityId);
    if (moves) edits.leaveRecord(() => store.setFollowAgent(true));
    else store.setFollowAgent(enabled);
  };

  useShortcuts({
    onPalette: () => {
      if (overlay === "palette") closeOverlay();
      else if (overlay === null && !isDialogOpen()) setOverlay("palette");
    },
    onDrawer: () => ready && layout.toggleDrawer(),
    onDock: () => ready && shown.toggleDock(),
    onFill: () => {
      const { full, mapId } = heldMap.store.getSnapshot();
      if (!canFill || mapId === null) return false;
      heldMap.store.dispatch({ type: "fill", full: !full });
      return true;
    },
    onEscape: () => {
      if (isMapShown && stepBackRef.current?.()) return true;
      if (layout.closeTop()) return true;
      if (!atLibrary || !ready) return false;
      leaveLibrary();
      return true;
    },
  });

  const escapeCloses = layout.canCloseTop || (atLibrary && ready !== null);
  const schema = ready?.schemas.find((s) => s.id === selection?.schemaId);
  const inspector =
    ready &&
    selection &&
    (schema ? (
      <SelectedRecord
        ready={ready}
        schema={schema}
        entityId={selection.entityId}
        title={selection.label}
        client={client}
        onReload={() => store.refresh()}
        {...edits.record}
        onLeaveCurrent={edits.leaveCurrentRecord}
        onJumpedChange={handleJumpedChange}
        resetToken={jumpReset}
        adjustments={adjustments}
        onNotify={notify}
        onSuggested={onSuggested}
        onSending={onSending}
        changes={changes}
        onGone={() => store.selectEntity(null)}
        agentFocus={state.agentFocus}
        followAgent={state.followAgent}
        canFollow={canFollow}
        onShowOnMap={can("map_view") ? showOnMap : undefined}
      />
    ) : (
      <SlimAlert tone="info" title={`${selection.label ?? selection.entityId}:`}>
        this game has no editor for it.
      </SlimAlert>
    ));

  const commits = {
    onCommitted: () => store.refresh(),
    onBeforeCommit: edits.chat.onBeforeCommit,
    onBeforeRestore: edits.chat.onBeforeRestore,
    onNotify: notify,
  };
  const agentReads = recordsRead(state.activity, ready?.proposals ?? []);
  const pendingCount = ready ? countWaiting(ready.proposals, ready.project.project.head_rev) : 0;

  return (
    <AppContext toasts={toastManager} reviewed={reviewed}>
      <WorkbenchShell
        client={client}
        state={state}
        layout={shown}
        full={isFull}
        fill={fill}
        schemeId={scheme}
        pendingCount={pendingCount}
        atLibrary={atLibrary}
        agent={
          hasAgents ? { status: isChecking ? null : agentStatus, onOpen: openAgents } : undefined
        }
        onOpenPalette={() => setOverlay("palette")}
        onOpenProject={canOpen ? () => setOverlay("open") : undefined}
        onLibrary={canOpen && ready ? () => setAtLibrary((shown) => !shown) : undefined}
        onReconnect={() => void store.reconnect()}
        exportPatchAction={exportPatchAction}
        onFollowAgent={ready ? toggleFollow : undefined}
        centre={
          <div ref={centreRef} className="ws-centre-stack">
            {state.connection.status === "error" && (
              <SlimAlert tone="danger" title="This project didn't open.">
                {state.connection.error.message}
              </SlimAlert>
            )}
            {showLibrary && (
              <LibraryHome
                {...libraryActions}
                // Reloads after the library dialog, which can rename or delete what this lists.
                key={String(overlay === "open")}
                activeProjectId={projectId}
                openTitle={project?.title}
                onBack={leaveLibrary}
                onOpened={openFromLibrary}
              />
            )}
            {ready && project && (
              <div className="ws-chat-slot" hidden={showLibrary}>
                <AgentChatPane
                  key={project.id}
                  client={client}
                  projectId={project.id}
                  projectTitle={project.title}
                  headRev={headRev}
                  romSize={ready.project.header.rom_size}
                  loadedRev={loadedRev}
                  schemas={ready.schemas}
                  activity={state.activity}
                  isAnswering={isAnswering(state.turn)}
                  proposals={ready.proposals}
                  agentStatus={agentStatus}
                  isChecking={isChecking}
                  message={message}
                  map={hasMaps && isAtMap ? heldMap.store : undefined}
                  point={hasMaps ? point : undefined}
                  onMap={shownOnMap}
                  canEdit={can("entity_edit")}
                  onSetUpAgent={openAgents}
                  cliAgents={cliAgents}
                  onAgentStatus={setAgentStatus}
                  escapeCloses={escapeCloses}
                  links={links}
                  adjustments={adjustments}
                  onSending={adjustments.sending}
                  onLoadLatest={canPlay ? loadLatest : undefined}
                  onUnsavedChange={edits.chat.onUnsavedChange}
                  {...commits}
                />
              </div>
            )}
          </div>
        }
        drawer={
          ready &&
          project && (
            <ToolPanels
              key={project.id}
              client={client}
              projectId={project.id}
              headRev={headRev}
              romSize={ready.project.header.rom_size}
              capabilities={ready.project.capabilities}
              schemas={ready.schemas}
              proposals={ready.proposals}
              activity={state.activity}
              scheme={scheme}
              tool={layout.tool}
              views={views}
              onViews={setViews}
              onOpenTool={(tool) => openTool(tool, { focus: true })}
              inspector={inspector}
              adjustments={adjustments}
              suggested={suggested}
              onSuggested={onSuggested}
              onSending={onSending}
              recordEdits={edits.record}
              onLeaveRecord={edits.leaveRecord}
              map={
                <TellingMap
                  shown={shownOnMap}
                  client={client}
                  projectId={project.id}
                  headRev={headRev}
                  store={heldMap.store}
                  fill={fill}
                  stepBackRef={stepBackRef}
                  schemas={ready.schemas}
                  capabilities={ready.project.capabilities}
                  edits={edits.map}
                  onCommitted={commits.onCommitted}
                  onNotify={notify}
                  onSelectLinkedEntity={openEntity}
                  openLook={openLook}
                  onMapLook={onMapLook}
                  isFollowed={state.followAgent}
                  activity={state.activity}
                  proposals={ready.proposals}
                  changes={changes}
                  adjustments={adjustments}
                  points={points}
                  pointsBack={
                    isSetUp
                      ? { label: isBoxShown ? "Done" : "Back to message", run: toMessage }
                      : undefined
                  }
                  askAbout={
                    isSetUp
                      ? { reveal: revealMessageForMenu, focusRef: message.box, isBoxShown }
                      : undefined
                  }
                  agentWants={state.agentWants}
                  onBackElsewhere={openForAgent}
                  onLoadLatest={
                    canPlay && loadedRev !== null && loadedRev < headRev ? loadLatest : undefined
                  }
                />
              }
              onSelectEntity={(next) => {
                if (next) return openEntity(next);
                edits.leaveRecord(() => {
                  store.selectEntity(null);
                  openTool("entities", { focus: true });
                });
              }}
              {...commits}
            />
          )
        }
        emulator={
          <EmulatorPane
            client={client}
            project={ready?.project ?? null}
            scheme={scheme}
            reloadRef={reloadRef}
            onLookInside={() => setOverlay("inside")}
            escapeCloses={escapeCloses}
            onLoadedRevChange={setLoadedRev}
            agentKeys={state.emuAgentKeys}
            agentReads={agentReads}
            proposals={ready?.proposals}
            onNotify={notify}
          />
        }
      />
      {hasAgents && (
        <AgentsDialog
          open={overlay === "agents"}
          onClose={closeOverlay}
          agent={agent}
          agents={cliAgents}
          mcp={client.mcp}
          status={agentStatus}
          onStatus={setAgentStatus}
          losesChat={buildChatTimeline(overlay === "agents" ? state.activity : [], []).some(
            ({ kind }) => kind === "prompt" || kind === "assistant",
          )}
        />
      )}
      {ready && project && (
        <LookInside
          open={overlay === "inside"}
          project={ready.project}
          proposals={ready.proposals}
          loadedRev={loadedRev}
          onClose={closeOverlay}
          onSchemeChange={(next) => setPicked({ projectId: project.id, scheme: next })}
          onReviewSuggestions={() => {
            closeOverlay();
            setAtLibrary(false);
          }}
          onReload={
            canPlay
              ? () => {
                  closeOverlay();
                  void loadLatest();
                }
              : undefined
          }
          onCompareWith={(rev) => {
            closeOverlay();
            openChanges(rev - 1, rev);
          }}
          onShowOriginal={() => {
            closeOverlay();
            openBytes(0, 0);
          }}
        />
      )}
      <ProjectLibraryDialog
        {...libraryActions}
        open={overlay === "open"}
        onClose={closeOverlay}
        activeProjectId={projectId}
        onOpenAiSetup={hasAgents ? openAgents : undefined}
        onOpened={showProject}
      />
      <NewProjectDialog
        open={overlay === "new"}
        onClose={closeOverlay}
        client={client}
        pickRom={pickRom}
        onCreated={openFromLibrary}
      />
      <DiscardEditsDialog
        {...discardQuestion}
        discardFocusRef={discardQuestion.mapFocusRef ?? discardFocus}
      />
      <CommandPalette
        open={overlay === "palette"}
        client={client}
        state={state}
        onSelect={openEntity}
        onClose={closeOverlay}
        fallbackFocusRef={discardFocus}
      />
      <Toast.Viewport
        placement="bottom-end"
        className="wb-toast-viewport"
        aria-label="Notifications"
      />
    </AppContext>
  );
}
