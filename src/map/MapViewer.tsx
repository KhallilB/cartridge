import { Button, ToggleButton } from "@kb.ui/react";
import {
  type Ref,
  type RefObject,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { type AdjustmentStore, useAdjustmentStore } from "../approvals/adjustments";
import { SaveFooter } from "../inspector/SaveFooter";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import { resolveEditCapability } from "../inspector/model";
import type { Changes } from "../inspector/movedRecords";
import type { MapGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import { type EntitySummary, parseEntitySearchResponse, parseErrorPayload } from "../ipc/contracts";
import type {
  CapabilityDescriptor,
  EntitySchema,
  ProposalSummary,
  StudioEvent,
} from "../ipc/types";
import { SearchableList } from "../outcome/ValueRow";
import type { RecordRef } from "../outcome/model";
import { useSlow } from "../outcome/useSlow";
import type { AgentPane } from "../shell/agentPane";
import { type Fill, type Filled, useFillRoom } from "../shell/fill";
import { Icon } from "../shell/icons";
import { mixBoxes } from "../shell/layout";
import { isComposing } from "../shell/useShortcuts";
import type { EntitySelection } from "../state/studioStore";
import { ActionTooltip } from "../ui/ActionTooltip";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";
import { AgentNote, AgentStatus, SuggestedStatus } from "./AgentNote";
import { MapContextMenu, type MapMenuTarget } from "./MapContextMenu";
import { HeldNotice, MapEditor, SetAsideNotice, countFields } from "./MapEditor";
import { MapPeople, PickedMark } from "./MapPeople";
import { MapReview, WaitingFor } from "./MapReview";
import { type MapSpace, MapStage, type MapStageHandle } from "./MapStage";
import { PointNote, type PointNoteProps, PointStatus } from "./PointNote";
import { lastReadOn } from "./agentReads";
import { type Rect, ZOOM_MAX } from "./camera";
import {
  MAX_LOOK_SIDE,
  type MapLook,
  type MapMark,
  type Square,
  isOn,
  markKey,
  nextMark,
  refKey,
} from "./look";
import { mapLayout } from "./mapLayout";
import { METATILE_PX } from "./mapModel";
import { type MapStore, type Pick, escapeStep, useMapState } from "./mapStore";
import { isDrawnAlike, sidesOf } from "./place";
import { type LastPoint, type MapPoint, type MapPoints, pointArea, pointAt } from "./points";
import { useMapView } from "./useMapLook";
import {
  type MapSuggestion,
  moveSuggested,
  reviewedIn,
  useMapSuggestions,
} from "./useMapSuggestions";
import { canMarkMove } from "./whoCanMove";
import "./map.css";

const MAX_MAP_PAGES = 20;
const NO_ACTIVITY: readonly StudioEvent[] = [];
const NO_PROPOSALS: readonly ProposalSummary[] = [];
const NO_CHANGES: Changes = new Map();
const NO_POINTS: readonly MapPoint[] = [];
const never = () => () => {};
const [ROW, MARK] = [".crt-map-event-item", ".crt-map-mark"];
const EDITOR = ".crt-map-editor, .crt-map-review, .crt-map-foot > *";
const OFF = {
  "aria-disabled": true,
  "aria-description": "Pick someone first",
  "data-disabled": "",
} as const;
/** Whether something can take the focus back, and isn't under the map in a narrow window. */
function canReturn(to: HTMLElement | null, viewer: Element | null): to is HTMLElement {
  if (!to?.isConnected || !viewer || to.closest("[hidden], [inert]")) return false;
  const [a, b] = [to.getBoundingClientRect(), viewer.getBoundingClientRect()];
  const isOver = a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  return !to.matches(":disabled") && (viewer.contains(to) || !isOver);
}
/** All the buttons on the map when `on` is one of those, or else the rows of the list. */
const besides = (viewer: Element, on: HTMLElement) => [
  ...viewer.querySelectorAll<HTMLElement>(on.matches(MARK) ? MARK : ROW),
];

/** What floats over a filled window, seen from the corner of the map's space. */
function floatOver(body: Element, { float, space }: Filled): Rect {
  const [at, from] = [body.getBoundingClientRect(), space.getBoundingClientRect()];
  const [x, y] = [from.left + space.clientLeft, from.top + space.clientTop];
  return { ...float, x: x + float.x - at.left, y: y + float.y - at.top };
}

/** Keeps everything in its place as the panel changes size, without drawing it all again. */
function layOut(body: HTMLElement, fill: Fill | undefined, onPlaced: (space: MapSpace) => void) {
  const viewer = body.parentElement;
  let filled: Filled | null = null;
  /** The editor's place in the panel and in a filled window. */
  let ends: readonly [Rect, Rect] | null = null;
  const move = () => {
    const aside = body.querySelector<HTMLElement>(".crt-map-sidebar");
    if (!aside) return;
    const at = ends && fill && mixBoxes(...ends, fill.at());
    aside.style.transform = at ? `translate(${at.x}px, ${at.y}px)` : "";
    aside.style.width = at ? `${at.w}px` : "";
    aside.style.height = at ? `${at.h}px` : "";
  };
  const place = () => {
    filled = fill?.get() ?? null;
    const kept = filled && `calc(${filled.rest}px - 2 * var(--crt-pane-pad))`;
    viewer?.style.setProperty("--crt-map-toolbar", kept);
    body.style.width = filled ? `${filled.wide}px` : "";
    const [w, h] = [body.clientWidth, body.clientHeight];
    // A closed panel has no size, and opens again as it was.
    if (!w || !h) return;
    const own = mapLayout(filled?.rest ?? w, h, null, true);
    const over = filled && mapLayout(w, h, floatOver(body, filled), true);
    const isBeside = own.editor.x > 0;
    body.dataset.editor = filled?.full ? "over" : isBeside ? "beside" : "under";
    // All of the window until it is back, so the canvas changes size only once each way.
    const stage = over?.stage ?? own.stage;
    for (const [name, rect] of Object.entries({ stage, editor: own.editor }))
      for (const [side, px] of Object.entries(rect))
        body.style.setProperty(`--crt-${name}-${side}`, `${px}px`);
    ends = over && [own.editor, over.editor];
    move();
    if (!over || !filled?.full)
      return onPlaced({ full: false, isBeside, clear: own.clear, covered: [] });
    const covered = [over.editor, ...(over.chat ? [over.chat] : [])];
    onPlaced({ full: true, isBeside, clear: over.clear, covered });
  };
  place();
  const unsubscribe = fill?.subscribe(() => (fill.get() === filled ? move() : place()));
  const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
  sizes?.observe(body);
  return () => {
    unsubscribe?.();
    sizes?.disconnect();
  };
}

export interface MapViewerProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  /** Held by the owner, since this viewer unmounts whenever its tab is left. */
  readonly store: MapStore;
  readonly onSelectLinkedEntity: (selection: EntitySelection) => void;
  readonly schemas: readonly EntitySchema[];
  readonly capabilities: readonly CapabilityDescriptor[];
  /** Asked before changes would be lost. */
  readonly edits: MapGuard;
  readonly onCommitted: (rev: number) => void | Promise<void>;
  readonly onNotify: (notice: InspectorNotice) => void;
  /** Only while a game runs an older version. */
  readonly onLoadLatest?: (() => Promise<void> | void) | undefined;
  /** How the panel is laid out while it fills the window. */
  readonly fill?: Fill | undefined;
  /** Goes back one step, for an Escape pressed elsewhere. Says whether there was one. */
  readonly stepBackRef?: Ref<() => boolean>;
  /** Gets what is on the map, while that is of the latest version. */
  readonly openLook?: RefObject<MapLook | null>;
  /** Tells the owner whenever the open map's marks and name finish loading for this version. */
  readonly onMapLook?: (look: MapLook) => void;
  /** Whether Follow agent is on. */
  readonly isFollowed?: boolean;
  /** Tells what the agent reads. */
  readonly activity?: readonly StudioEvent[];
  /** Every suggestion of the project, and what the person changed in each. */
  readonly proposals?: readonly ProposalSummary[];
  /** What suggestions made in Records do. */
  readonly changes?: Changes;
  readonly adjustments?: AdjustmentStore;
  /** Where what you point at goes. Without it there is no Point. */
  readonly points?: MapPoints;
  readonly pointsBack?: PointNoteProps["back"];
  /** Moves focus to the chat message box after picking from "Ask about this"; absent without built-in agent. */
  readonly askAbout?: {
    /** Brings the chat box into view if covered; leaves focusing to the menu or dialog when already visible. */
    readonly reveal: () => void;
    readonly focusRef: RefObject<HTMLTextAreaElement | null>;
    readonly isBoxShown: boolean;
  };
  /** The pane the agent asked for after what it points to. */
  readonly agentWants?: AgentPane | null;
  /** Opens that, or what it points to off the map. `onShow` runs once nothing is in the way. */
  readonly onBackElsewhere?: (onShow: () => void) => void;
}

export function MapViewer({
  client,
  projectId,
  headRev,
  store,
  onSelectLinkedEntity,
  schemas,
  capabilities,
  edits,
  onCommitted,
  onNotify,
  onLoadLatest,
  fill,
  stepBackRef,
  openLook,
  onMapLook,
  isFollowed = false,
  activity = NO_ACTIVITY,
  proposals = NO_PROPOSALS,
  changes = NO_CHANGES,
  adjustments: shared,
  points,
  pointsBack,
  askAbout,
  agentWants = null,
  onBackElsewhere,
}: MapViewerProps) {
  // All but the drag, which would draw everything again on each square.
  const mapId = useMapState(store, (state) => state.mapId);
  const pick = useMapState(store, (state) => state.pick);
  const follow = useMapState(store, (state) => state.follow);
  const view = useMapState(store, (state) => state.camera);
  const least = useMapState(store, (state) => state.least);
  const draft = useMapState(store, (state) => state.draft);
  const setAside = useMapState(store, (state) => state.setAside);
  const discards = useMapState(store, (state) => state.discards);
  const saved = useMapState(store, (state) => state.saved);
  const place = useMapState(store, (state) => state.place);
  const showing = useMapState(store, (state) => state.showing);
  const full = useMapState(store, (state) => state.full);
  const review = useMapState(store, (state) => state.review);
  const pointing = useMapState(store, (state) => state.pointing);
  const allPoints = useSyncExternalStore(
    points?.subscribe ?? never,
    points?.get ?? (() => NO_POINTS),
  );
  const isPointsFull = useSyncExternalStore(
    points?.subscribe ?? never,
    points?.isFull ?? (() => false),
  );
  const [lastPoint, setLastPoint] = useState<LastPoint | null>(null);
  const [cursorNote, setCursorNote] = useState<string | null>(null);
  const [menuTarget, setMenuTarget] = useState<MapMenuTarget | null>(null);
  const reviewedId = review?.proposalId ?? null;
  /** Why the last review ended by itself, for as long as who was picked then still is. */
  const [ended, setEnded] = useState<{ readonly why: string; readonly at: string } | null>(null);
  const [maps, setMaps] = useState<readonly EntitySummary[] | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const viewer = useRef<HTMLElement>(null);
  /** What has focus in here, and which row of the list or button on the map it is, or -1. */
  const focused = useRef<{ readonly on: HTMLElement; readonly at: number }>(null);
  const stage = useRef<MapStageHandle>(null);
  const space = useRef<MapSpace>(null);
  const bodyRef = useCallback(
    (body: HTMLElement | null) => {
      if (!body) return;
      return layOut(body, fill, (next) => {
        space.current = next;
        stage.current?.measure();
      });
    },
    [fill],
  );
  const scroller = useRef<HTMLDivElement>(null);
  const [foot, setFoot] = useState<HTMLElement | null>(null);
  const back = useRef<HTMLButtonElement>(null);
  const closeReview = useRef<HTMLButtonElement>(null);
  /** What had the focus when a review opened. */
  const opener = useRef<HTMLElement | null>(null);
  /** Whose row takes the focus once the list is there again. */
  const returnTo = useRef<string>(null);
  const { rev, art, look } = useMapView(client, projectId, mapId, headRev);
  const waiting = art.status === "ready" && (look.status === "loading" || rev !== headRev);
  const slow = useSlow(waiting, `${mapId} ${headRev}`);
  const newer = rev !== headRev && `Loading ${formatVersionLabel(headRev)}…`;

  useEffect(() => {
    let active = true;
    setListError(null);
    const loadMaps = async () => {
      const items: EntitySummary[] = [];
      for (let page = 0, offset = 0; page < MAX_MAP_PAGES; page++) {
        const raw = await client.invokeCommand("entity_search", {
          project_id: projectId,
          schema_id: "maps",
          rev: headRev,
          offset,
          limit: 100,
        });
        if (!active) return;
        const parsed = parseEntitySearchResponse(raw);
        if (!parsed.ok) throw new Error(parsed.error);
        items.push(...parsed.value.items);
        if (!parsed.value.truncated || parsed.value.next_offset === null) break;
        offset = parsed.value.next_offset;
      }
      setMaps(items);
      if (!items.some((m) => m.id === store.getSnapshot().mapId))
        store.dispatch({ type: "openMap", mapId: items[0]?.id ?? null });
    };
    void loadMaps().catch((err) => {
      if (active) setListError(parseErrorPayload(err).message);
    });
    return () => {
      active = false;
    };
  }, [client, headRev, projectId, store]);

  // Before the editor can show or save your changes on whoever has that id in this version.
  // biome-ignore lint/correctness/useExhaustiveDependencies: another pick or draft is read again.
  useLayoutEffect(() => {
    if (look.status !== "ready") return;
    const { madeFor } = store.getSnapshot();
    const canMove =
      madeFor !== null && canMarkMove(madeFor.mark, [madeFor.rev, rev], proposals, changes);
    const isChanged = draft.length > 0 || edits.hasOwn();
    store.dispatch({ type: "read", look: look.value, rev, isChanged, canMove });
  }, [look, rev, proposals, changes, pick, draft, edits, store]);

  const { onUnsavedChange } = edits;
  const unsaved = draft.length > 0;
  useEffect(() => {
    onUnsavedChange("draft", unsaved);
    return () => onUnsavedChange("draft", false);
  }, [onUnsavedChange, unsaved]);

  const pickedKey = pick?.key ?? null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: whoever is picked starts at the top.
  useLayoutEffect(() => {
    if (scroller.current) scroller.current.scrollTop = 0;
    const name = scroller.current?.querySelector(".crt-map-picked h3");
    if (name) stage.current?.fly(name);
  }, [pickedKey]);

  const rowOf = (key: string | null) =>
    [...(viewer.current?.querySelectorAll<HTMLElement>(ROW) ?? [])].find(
      (row) => row.dataset.key === key,
    );
  useLayoutEffect(() => {
    if (reviewedId !== null) {
      opener.current = document.activeElement as HTMLElement | null;
      // That was about another one.
      setEnded(null);
      return;
    }
    const wasInIt = focused.current?.on.isConnected === false;
    if (!wasInIt || !canReturn(opener.current, viewer.current)) return;
    focused.current = null;
    opener.current.focus({ preventScroll: true });
  }, [reviewedId]);
  /** It stays while it goes from map to map, also to one that can't be drawn, as it leads back. */
  const isStepping = review?.stepped === true && maps?.length !== 0;
  // Without a map there is no review beside it, and its other cards are needed.
  const isUndrawn = !isStepping && (maps?.length === 0 || art.status === "error");
  useLayoutEffect(() => {
    if (isUndrawn && reviewedId !== null) store.dispatch({ type: "closeReview" });
  }, [isUndrawn, reviewedId, store]);
  // Whatever had focus may be gone after any render, and focus must not fall to the page.
  useLayoutEffect(() => {
    if (!viewer.current) return;
    if (returnTo.current !== null) {
      (rowOf(returnTo.current) ?? viewer.current).focus();
      returnTo.current = null;
    }
    if (!focused.current) return;
    const { on, at } = focused.current;
    const rows = besides(viewer.current, on);
    if (on.isConnected && !on.matches(":disabled")) focused.current = { on, at: rows.indexOf(on) };
    else (rows[Math.min(at, rows.length - 1)] ?? back.current ?? viewer.current).focus();
  });

  // Without a map on screen there is nothing to zoom, but your view is kept for when there is.
  const camera = art.status === "ready" ? view : null;
  const read = look.status === "ready" ? look.value : null;
  const isTooLarge =
    art.status === "ready" &&
    Math.max(art.value.widthPx, art.value.heightPx) > MAX_LOOK_SIDE * METATILE_PX;
  const unpointableReason =
    art.status === "error"
      ? "This map can't be loaded"
      : look.status === "error"
        ? isTooLarge
          ? "This map is too large to point on"
          : "What is on this map can't be read"
        : null;
  useLayoutEffect(() => {
    store.dispatch({ type: "setUnpointable", reason: unpointableReason });
  }, [unpointableReason, store]);
  const current = rev === headRev ? read : null;
  useLayoutEffect(() => {
    if (current) onMapLook?.(current);
  }, [onMapLook, current]);
  useLayoutEffect(() => {
    if (!openLook) return;
    openLook.current = current;
    return () => {
      openLook.current = null;
    };
  }, [openLook, current]);
  useLayoutEffect(() => {
    if (current) points?.follow(current);
  }, [points, current]);
  const pointsHere = useMemo(
    () => allPoints.filter((point) => point.mapId === mapId),
    [allPoints, mapId],
  );
  const adjustments = useAdjustmentStore(shared);
  const project = { client, projectId, headRev, schemas };
  const suggested = useMapSuggestions({
    ...project,
    proposals,
    adjustments,
    look: current,
    reviewedId,
  });
  const sides = useMemo(() => {
    const mark = read?.marks.find((mark) => markKey(mark) === pickedKey);
    return mark ? sidesOf(mark, place, draft, rev) : null;
  }, [read, pickedKey, place, draft, rev]);
  const isReviewing = reviewedId !== null;
  /** With whoever is picked as the side that is shown has them. */
  const shown = useMemo(() => {
    const side = sides?.[showing];
    const mark = side && read?.marks.find((mark) => markKey(mark) === markKey(side));
    // Your changes are set aside during a review.
    if (!read || !mark || isReviewing || isDrawnAlike(mark, side)) return read;
    return { ...read, marks: read.marks.map((each) => (each === mark ? side : each)) };
  }, [read, sides, showing, isReviewing]);
  const canCompare = draft.length > 0 && sides !== null && !isDrawnAlike(sides.now, sides.after);
  const picked = shown?.marks.find((mark) => markKey(mark) === pickedKey);
  /** Asks first if that loses changes. `rowKey` is for a way back to the list. */
  const leave = (go: () => void, rowKey: string | null = null) => {
    const from = document.activeElement as HTMLElement | null;
    const focusAfter = {
      get current() {
        const places = [rowOf(rowKey), from, back.current, viewer.current];
        return places.find((el) => el?.isConnected && el !== document.body) || null;
      },
    };
    edits.onLeave(() => {
      store.dispatch({ type: "discard" });
      go();
    }, focusAfter);
  };
  const openOther = (next: string, then?: () => void) =>
    leave(() => {
      store.dispatch({ type: "openMap", mapId: next });
      then?.();
    });
  const goTo = (pick: Pick) => leave(() => store.dispatch({ type: "pick", pick }));
  /** Points at someone there, or at the square. The map has them where your changes put them. */
  const onPoint = (at: Square, under: readonly MapMark[], byPointer: boolean) => {
    if (byPointer) points?.focus();
    if (!points || !read) return;
    const keys = under.map(markKey);
    const known = keys.flatMap((key) => read.marks.find((mark) => markKey(mark) === key) ?? []);
    // Ignore clicks on the off-map stage margin, while still allowing tall sprites above y = 0.
    if (known.length === 0 && !isOn(read, at)) return;
    setLastPoint(pointAt(points, read, at, known, lastPoint, byPointer));
  };
  /** Marks a normalized area, or falls back to a single point when start and end match. */
  const onPointArea = (from: Square, to: Square, under: readonly MapMark[], byPointer: boolean) => {
    if (byPointer) points?.focus();
    if (!points || !read) return;
    const keys = under.map(markKey);
    const known = keys.flatMap((key) => read.marks.find((mark) => markKey(mark) === key) ?? []);
    setLastPoint(pointArea(points, read, from, to, known, lastPoint, byPointer));
  };
  const onMenu = askAbout
    ? (mark: MapMark, x: number, y: number, opener: HTMLElement) =>
        setMenuTarget({ mark, x, y, opener })
    : undefined;
  const onAskAbout = (mark: MapMark) => {
    if (!askAbout || mapId === null) return;
    const key = markKey(mark);
    if (key === pickedKey) {
      edits.onStay();
      store.dispatch({ type: "stopPointing" });
      store.dispatch({ type: "includePick" });
      if (isReviewing) store.dispatch({ type: "closeReview" });
      askAbout.reveal();
      return;
    }
    edits.onLeave(() => {
      store.dispatch({ type: "discard" });
      store.dispatch({ type: "stopPointing" });
      store.dispatch({ type: "pick", pick: { mapId, key } });
      store.dispatch({ type: "includePick" });
      askAbout.reveal();
    }, askAbout.focusRef);
  };
  const onPick = (mark: MapMark, bring = false) => {
    if (pointing) return onPoint(mark, [mark], false);
    const key = markKey(mark);
    if (key === pickedKey) {
      edits.onStay();
      if (isReviewing) store.dispatch({ type: "closeReview" });
    } else if (mapId !== null) goTo({ mapId, key, bring });
  };
  const goBack = () => {
    // From the chat, the focus stays there.
    const isHere = viewer.current?.contains(document.activeElement);
    const row = isHere || document.activeElement === document.body ? pickedKey : null;
    leave(() => {
      store.dispatch({ type: "clearPick" });
      returnTo.current = row;
    }, row);
  };
  const hasRoom = useFillRoom(fill);
  const onFill = () => store.dispatch({ type: "fill", full: !full });
  const nextStep = () => {
    const step = escapeStep(store.getSnapshot());
    return step?.type === "clearPick" && !picked ? null : step;
  };
  const stepBack = () => {
    if (stage.current?.cancelPointArea()) return true;
    const step = nextStep();
    if (step?.type === "clearPick") goBack();
    else if (step) store.dispatch(step);
    return step !== null;
  };
  useImperativeHandle(stepBackRef, () => stepBack);
  const heldStatus = useRef<HTMLOutputElement>(null);
  const hasSchema = ({ record }: MapMark) => schemas.some(({ id }) => id === record?.schema_id);
  const canShow = picked && hasSchema(picked);
  const isEditing = art.status === "ready" && Boolean(canShow);
  // A drop can still wait to be read, and must not be written once they are back.
  useLayoutEffect(() => {
    if (!isEditing) store.dispatch({ type: "dragCancel" });
  }, [isEditing, store]);
  // The square was chosen on the version that was shown, even if nothing of theirs was read yet.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new version, known and then shown.
  useLayoutEffect(() => store.dispatch({ type: "dragCancel" }), [headRev, rev, store]);
  const { editable } = resolveEditCapability(capabilities);

  const waitingFor = suggested.filter(({ key }) => key === pickedKey);
  const reviewed = reviewedIn(suggested, review);
  const openReview = ({ proposalId, person }: MapSuggestion) =>
    store.dispatch({ type: "openReview", proposalId, person, bring: true });
  useEffect(() => {
    if (!review?.bring || !reviewed) return;
    stage.current?.reveal(reviewed.mark);
    store.dispatch({ type: "reviewShown" });
  }, [review, reviewed, store]);

  const arrived = pick?.bring ? picked : undefined;
  useEffect(() => {
    if (!arrived || !pick) return;
    stage.current?.reveal(arrived);
    const on = document.activeElement;
    // The pressed row, link or button is gone. Leaves you alone if you went elsewhere meanwhile.
    const isHere = viewer.current?.contains(on) || on?.contains(viewer.current);
    if (on !== document.body && isHere) back.current?.focus();
    store.dispatch({ type: "pick", pick: { mapId: pick.mapId, key: pick.key } });
  }, [arrived, pick, store]);

  const shows = useMapState(store, (state) => state.shows);
  const isRead = look.status !== "loading";
  useEffect(() => {
    if (shows === null || !isRead) return;
    // The panel that opens takes the focus first.
    const later = setTimeout(() => {
      const mark = shown?.marks.find((mark) => markKey(mark) === shows);
      const on = document.activeElement;
      const isHere = !on || on.contains(viewer.current) || viewer.current?.contains(on);
      store.dispatch({ type: "lookedAt" });
      if (!mark) return;
      stage.current?.reveal(mark);
      const buttons = viewer.current?.querySelectorAll<HTMLElement>(MARK) ?? [];
      if (isHere) [...buttons].find((button) => button.dataset.key === shows)?.focus();
    });
    return () => clearTimeout(later);
  }, [shows, isRead, shown, store]);

  const lastRead = useMemo(() => read && lastReadOn(read, activity), [read, activity]);
  const [readKey, readX, readY] = [lastRead?.key, lastRead?.square?.x, lastRead?.square?.y];
  /** The same one for as long as nothing else is read, as each new one gets its own ring. */
  const reading = useMemo(() => {
    if (readKey === undefined) return null;
    const square = readX === undefined || readY === undefined ? null : { x: readX, y: readY };
    return { key: readKey, square };
  }, [readKey, readX, readY]);

  /** Changes to someone the map no longer shows. In a review on another map they only wait. */
  const held = canShow || review?.away || look.status === "loading" ? 0 : countFields(draft);

  /** The map can have hundreds of marks to tab through. */
  const skipMap = () =>
    (
      closeReview.current ??
      back.current ??
      viewer.current?.querySelector<HTMLElement>(ROW)
    )?.focus();
  const skipBack = () => viewer.current?.querySelector<HTMLElement>(".crt-map-canvas")?.focus();
  const hasMarks = shown !== null && shown.marks.length > 0;
  const skip = { size: "sm", variant: "secondary", className: "crt-map-skip" } as const;
  const openRecord = ({ schema_id, id }: RecordRef, name: string | null) =>
    onSelectLinkedEntity({ schemaId: schema_id, entityId: id, label: name });

  const mapOptions = useMemo(
    () => (maps ?? []).map((m) => ({ value: m.id, label: m.label })),
    [maps],
  );
  const mapNames = useMemo(() => new Map((maps ?? []).map((m) => [m.id, m.label])), [maps]);

  const agent = { store, isFollowed, wants: agentWants, look: shown, mapNames, schemas };
  /** The button goes away, and anything else here that took its focus could hold the agent off. */
  const rest = () => {
    if (!viewer.current) return;
    viewer.current.dataset.focusRest = "";
    // A dialog that closes hands the focus on to what is in here, unless this is a tab stop.
    viewer.current.tabIndex = 0;
    viewer.current.focus();
  };
  const backToAgent = (isElsewhere: boolean) => {
    const resume = () => store.dispatch({ type: "resumeAgent" });
    if (isElsewhere) return onBackElsewhere?.(resume);
    const { agentLook } = store.getSnapshot();
    const go = () => {
      resume();
      store.dispatch({ type: "goToAgent", isAsked: true });
      rest();
    };
    if (agentLook && agentLook.mapId !== mapId) leave(go);
    else go();
  };

  /** The review can be gone by the time a question about it is answered. */
  const afterQuestion = {
    get current() {
      return [closeReview.current, back.current, viewer.current].find((el) => el) ?? null;
    },
  };
  const whoIsPicked = () => {
    const { mapId, pick } = store.getSnapshot();
    return `${mapId} ${pick?.key}`;
  };
  const isPickShown = picked !== undefined && !isReviewing;
  const canFollowChange = isReviewing
    ? suggested.some(({ proposalId }) => proposalId === reviewedId)
    : picked !== undefined;

  const pointOff = unpointableReason
    ? {
        "aria-disabled": true,
        "aria-description": unpointableReason,
        "data-disabled": "",
      }
    : null;

  const noArt =
    art.status === "error" ? (
      <p className="wb-empty" role="alert">
        This map can't be loaded: {art.message}
      </p>
    ) : (
      <p className="wb-empty">Loading map…</p>
    );

  return (
    <section
      ref={viewer}
      className="crt-map-viewer"
      aria-label="Map viewer"
      tabIndex={-1}
      onKeyDownCapture={(e) => {
        // It ends what is being composed, and must not also clear the pick or close the panel.
        if (e.key === "Escape" && isComposing(e.nativeEvent)) e.stopPropagation();
      }}
      onKeyDown={(e) => {
        // One step at a time: a list that is open, then those of the map, then the panel.
        if (e.key !== "Escape" || !nextStep()) return;
        // A button that is off refuses every key, but has no use for this one.
        const isOff = (e.target as Element).matches("[aria-disabled=true]");
        if (e.defaultPrevented && !isOff) return;
        // Held down, it is still the press that brought you here.
        if (e.repeat) return;
        e.preventDefault();
        stepBack();
      }}
      onFocus={({ currentTarget, target }) => {
        // The editor keeps its own focus while it is there, and a list it opens isn't in here.
        const on = target.closest<HTMLElement>(EDITOR) ?? target;
        const at = besides(currentTarget, on).indexOf(on);
        focused.current = currentTarget.contains(target) ? { on, at } : null;
      }}
      onBlur={({ target }) => {
        // Leaving the window also blurs, but keeps the focus here for when you come back.
        if (document.activeElement === target) return;
        focused.current = null;
        if (target !== viewer.current) return;
        delete viewer.current.dataset.focusRest;
        viewer.current.tabIndex = -1;
      }}
    >
      <div className="crt-map-toolbar">
        <SearchableList
          label="Map"
          options={mapOptions}
          value={mapId ?? ""}
          onPick={(next) => openOther(next)}
        />
        <div className="crt-map-zoom">
          <span className="wb-palette-meta crt-voice-counts">
            {formatVersionLabel(rev)}
            {camera && ` · ${Number(camera.zoom.toFixed(2))}x`}
          </span>
          {points &&
            (pointOff ? (
              <ActionTooltip label={pointOff["aria-description"]}>
                <ToggleButton size="sm" pressed={false} {...pointOff} onPressedChange={() => {}}>
                  Point
                </ToggleButton>
              </ActionTooltip>
            ) : (
              <ToggleButton
                size="sm"
                pressed={pointing}
                disabled={!camera}
                onPressedChange={(on) =>
                  store.dispatch({ type: on ? "startPointing" : "stopPointing" })
                }
              >
                Point
              </ToggleButton>
            ))}
          <ToggleButton
            size="sm"
            pressed={follow === "whole"}
            disabled={!camera}
            onPressedChange={(on) => stage.current?.follow(on)}
          >
            Whole map
          </ToggleButton>
          <ActionTooltip
            label={
              isReviewing
                ? "Show all that this suggestion changes"
                : picked
                  ? "Show all that you change about them"
                  : "Pick someone first"
            }
          >
            <ToggleButton
              size="sm"
              pressed={follow === "change" && canFollowChange}
              disabled={!camera}
              // Still reached with Tab, so that it can say why it is off.
              {...(canFollowChange ? {} : OFF)}
              onPressedChange={(on) => canFollowChange && stage.current?.follow(on, "change")}
            >
              Follow change
            </ToggleButton>
          </ActionTooltip>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom out"
            disabled={!camera || camera.zoom <= least}
            focusableWhenDisabled
            onClick={() => stage.current?.zoom(-1)}
          >
            −
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom in"
            disabled={!camera || camera.zoom >= ZOOM_MAX}
            focusableWhenDisabled
            onClick={() => stage.current?.zoom(1)}
          >
            +
          </Button>
          {hasRoom && (
            <ActionTooltip label={full ? "Leave full window" : "Fill the window"} shortcut="F">
              <Button
                size="sm"
                variant="ghost"
                className="crt-map-fill"
                aria-label="Fill the window"
                aria-pressed={full}
                aria-keyshortcuts="F"
                disabled={mapId === null}
                onClick={onFill}
              >
                <Icon name="fill" size={14} />
              </Button>
            </ActionTooltip>
          )}
        </div>
      </div>

      <AgentStatus {...agent} />
      <SuggestedStatus suggested={suggested} />
      {points && (
        <PointStatus
          pointing={pointing}
          points={allPoints}
          isFull={isPointsFull}
          last={lastPoint?.n ?? null}
          cursorNote={cursorNote}
        />
      )}
      {points && (
        <PointNote
          pointing={pointing}
          points={allPoints}
          isFull={isPointsFull}
          onRemove={points.remove}
          back={pointsBack}
        />
      )}
      {listError ? (
        <p className="wb-empty" role="alert">
          The map list can't be loaded: {listError}
        </p>
      ) : null}

      {listError && !mapId ? null : maps?.length === 0 ? (
        <p className="wb-empty">This version has no maps.</p>
      ) : art.status !== "ready" && !isStepping ? (
        noArt
      ) : (
        <div ref={bodyRef} className="crt-map-body">
          {hasMarks && (
            <Button {...skip} onClick={skipMap}>
              {isReviewing
                ? "Skip to the review"
                : picked
                  ? "Skip to the editor"
                  : "Skip to the list"}
            </Button>
          )}
          {art.status !== "ready" ? (
            <div className="crt-map-stage">{noArt}</div>
          ) : (
            <MapStage
              key={mapId}
              ref={stage}
              mapId={mapId ?? ""}
              name={mapNames.get(mapId ?? "") ?? shown?.name ?? "this place"}
              image={art.value}
              look={shown}
              unread={look.status === "error"}
              source={{ client, projectId, rev }}
              pickedKey={isReviewing ? null : pickedKey}
              sides={isReviewing ? null : sides}
              showing={showing}
              store={store}
              space={space}
              read={reading}
              suggested={suggested}
              points={pointsHere}
              note={<AgentNote {...agent} onBack={backToAgent} />}
              onEmptyTwice={hasRoom ? onFill : undefined}
              canMove={(mark) => editable && mark.kind === "person" && hasSchema(mark)}
              onPick={(mark) => (mark ? onPick(mark) : goBack())}
              canMoveSuggested={({ proposalId }) => !adjustments.decision(proposalId)}
              onMoveSuggested={(each, to) => {
                const proposal = proposals.find(({ id }) => id === each.proposalId);
                moveSuggested(adjustments, proposal, each, to);
              }}
              onPointed={() => points?.focus()}
              onArea={onPointArea}
              onCursor={setCursorNote}
              onMenu={onMenu}
              onSquare={(x, y, under) => {
                if (pointing) return onPoint({ x, y }, under, true);
                // Empty ground keeps the pick, so a double click there can mean something else.
                const mark = nextMark(under, pickedKey);
                if (mark) onPick(mark);
              }}
            />
          )}
          {hasMarks && (
            <Button {...skip} onClick={skipBack}>
              Skip to the map
            </Button>
          )}
          <aside className="crt-map-sidebar">
            {review && (
              <div className="crt-map-scroll">
                <MapReview
                  {...project}
                  key={review.proposalId}
                  proposal={proposals.find(({ id }) => id === review.proposalId)}
                  adjustments={adjustments}
                  closeRef={closeReview}
                  takesFocus={review.bring === true}
                  setsAside={edits.hasOwn}
                  isNewer={review.isNewer === true}
                  onTakeNewer={(proposalId) => store.dispatch({ type: "takeNewer", proposalId })}
                  steps={{
                    mapId: mapId ?? "",
                    person: review.person,
                    onStart: (person) => store.dispatch({ type: "reviewStarts", person }),
                    onStep: ({ key, mapIds: [own = "", ...others] }) => {
                      // It is the same people on every map that shares them.
                      const isHere = !own || [own, ...others].includes(mapId ?? "");
                      const to = isHere ? (mapId ?? "") : own;
                      const go = () =>
                        store.dispatch({ type: "reviewPerson", person: key, mapId: to });
                      const from = document.activeElement as HTMLElement | null;
                      if (to === mapId) go();
                      else
                        edits.onStep(go, {
                          get current() {
                            return from?.isConnected ? from : afterQuestion.current;
                          },
                        });
                    },
                  }}
                  onClose={(why) => {
                    store.dispatch({ type: "closeReview" });
                    setEnded(why === null ? null : { why, at: whoIsPicked() });
                  }}
                  onOpenRecord={({ edit, name }) =>
                    openRecord({ schema_id: edit.schemaId, id: edit.entityId }, name)
                  }
                  onBeforeApprove={(run, after) => {
                    // The card doesn't say what is held, so that goes back and nothing is saved.
                    if (stage.current?.putBack()) return;
                    edits.onBeforeCommit(run, review.proposalId, afterQuestion, after);
                  }}
                  onUnsavedChange={onUnsavedChange}
                  onCommitted={async (rev) => {
                    await onCommitted(rev);
                    const title = `Saved as ${formatVersionLabel(rev)}`;
                    onNotify({ title, description: "Suggestion approved.", type: "success" });
                  }}
                  onRejected={() => onCommitted(headRev)}
                />
              </div>
            )}
            {/* Kept as it is during a review, with half-typed text and all. */}
            <div ref={scroller} className="crt-map-scroll" hidden={isReviewing}>
              {ended?.at === whoIsPicked() && !isReviewing && (
                <SlimAlert tone="info" title="The review closed.">
                  {ended.why}
                </SlimAlert>
              )}
              {setAside.length > 0 && (
                <SetAsideNotice
                  setAside={setAside}
                  schemas={schemas}
                  onSeen={() => store.dispatch({ type: "seenSetAside" })}
                />
              )}
              {/* Always there, so that a pick made on the map is read out. */}
              <div className="crt-map-picked" aria-live="polite">
                {picked && shown && (
                  <PickedMark
                    mark={picked}
                    look={shown}
                    store={store}
                    mapId={mapId ?? ""}
                    mapNames={mapNames}
                    backRef={back}
                    onBack={goBack}
                    // The pressed button goes away, so the viewer takes its focus.
                    onGoTo={(next) => openOther(next, () => viewer.current?.focus())}
                    onOpenRecord={openRecord}
                  />
                )}
              </div>
              {isPickShown && <WaitingFor suggested={waitingFor} onReview={openReview} />}
              {shown && !picked && (
                <MapPeople
                  look={shown}
                  mapNames={mapNames}
                  onPick={(mark) => onPick(mark, true)}
                  onMenu={onMenu}
                />
              )}
              {canShow && shown && picked.record && (
                <MapEditor
                  key={`${mapId} ${pickedKey}`}
                  client={client}
                  projectId={projectId}
                  rev={rev}
                  headRev={headRev}
                  look={shown}
                  name={picked.name}
                  person={picked.record}
                  linked={picked.linked}
                  schemas={schemas}
                  capabilities={capabilities}
                  draft={draft}
                  discards={discards}
                  canCompare={canCompare}
                  savedAs={saved?.key === pickedKey ? saved?.as : undefined}
                  store={store}
                  edits={edits}
                  foot={foot}
                  onOpenRecord={(record) => openRecord(record, null)}
                  onPickOther={(mapId, person) => goTo({ mapId, key: refKey(person), bring: true })}
                  onLoadLatest={onLoadLatest}
                  onCommitted={onCommitted}
                  onNotify={onNotify}
                />
              )}
              {slow && <p className="wb-empty">{newer || "Finding who is on this map…"}</p>}
              {look.status === "error" && (
                <p className="wb-empty" role="alert">
                  {isTooLarge
                    ? "This map is too large to show what is on it."
                    : `What is on this map can't be shown: ${look.message}`}
                </p>
              )}
            </div>
            <div ref={setFoot} className="crt-map-foot" hidden={isReviewing} />
          </aside>
        </div>
      )}
      {held > 0 && (
        <SaveFooter
          notice={<HeldNotice changes={held} />}
          changes={held}
          refreshing={false}
          saving={false}
          locked={false}
          canSave={false}
          statusRef={heldStatus}
          onDiscard={() => store.dispatch({ type: "discard" })}
        />
      )}
      {askAbout && (
        <MapContextMenu
          target={menuTarget}
          onClose={() => setMenuTarget(null)}
          onAskAbout={onAskAbout}
          focusTarget={askAbout.isBoxShown ? askAbout.focusRef : undefined}
        />
      )}
    </section>
  );
}
