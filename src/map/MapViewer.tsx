import { Button, ToggleButton } from "@kb.ui/react";
import {
  type KeyboardEvent,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { SaveFooter } from "../inspector/SaveFooter";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import type { MapGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import { type EntitySummary, parseEntitySearchResponse, parseErrorPayload } from "../ipc/contracts";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import { SearchableList } from "../outcome/ValueRow";
import { useSlow } from "../outcome/useSlow";
import { isComposing } from "../shell/useShortcuts";
import type { EntitySelection } from "../state/studioStore";
import { formatVersionLabel } from "../ui/versionLabel";
import { HeldNotice, MapEditor, countFields } from "./MapEditor";
import { MapPeople } from "./MapPeople";
import { MapStage, type MapStageHandle } from "./MapStage";
import { ZOOM_MAX } from "./camera";
import { MAX_LOOK_SIDE, type MapMark, markKey, nextMark } from "./look";
import { METATILE_PX } from "./mapModel";
import type { MapStore } from "./mapStore";
import { useMapView } from "./useMapLook";
import "./map.css";

const MAX_MAP_PAGES = 20;
const [ROW, MARK] = [".crt-map-event-item", ".crt-map-mark"];
const PICKED = `${ROW}[aria-pressed="true"]`;
/** All the buttons on the map when `on` is one of those, or else the rows of the list. */
const besides = (viewer: Element, on: HTMLElement) => [
  ...viewer.querySelectorAll<HTMLElement>(on.matches(MARK) ? MARK : ROW),
];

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
}: MapViewerProps) {
  const {
    mapId,
    pick,
    follow,
    camera: view,
    least,
    draft,
    discards,
  } = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const [maps, setMaps] = useState<readonly EntitySummary[] | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const viewer = useRef<HTMLElement>(null);
  /** What has focus in here, and which row of the list or button on the map it is, or -1. */
  const focused = useRef<{ readonly on: HTMLElement; readonly at: number }>(null);
  const stage = useRef<MapStageHandle>(null);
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

  const { onUnsavedChange } = edits;
  const unsaved = draft.length > 0;
  useEffect(() => {
    onUnsavedChange("draft", unsaved);
    return () => onUnsavedChange("draft", false);
  }, [onUnsavedChange, unsaved]);

  // Whatever had focus may be gone after any render, and focus must not fall to the page.
  useLayoutEffect(() => {
    if (!viewer.current || !focused.current) return;
    const { on, at } = focused.current;
    const rows = besides(viewer.current, on);
    if (on.isConnected && !on.matches(":disabled")) focused.current = { on, at: rows.indexOf(on) };
    else (rows[Math.min(at, rows.length - 1)] ?? viewer.current).focus();
  });

  // Without a map on screen there is nothing to zoom, but your view is kept for when there is.
  const camera = art.status === "ready" ? view : null;
  const shown = look.status === "ready" ? look.value : null;
  const pickedKey = pick?.key ?? null;
  /** Asks first if that loses changes. */
  const leave = (go: () => void) => {
    const from = document.activeElement as HTMLElement | null;
    const pickedRow = () => viewer.current?.querySelector<HTMLElement>(PICKED);
    const row = pickedRow();
    const focusAfter = {
      get current() {
        const places = [from?.matches(ROW) ? pickedRow() : null, from, row, viewer.current];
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
  /** `then` runs once they are picked, which can be after a question or never. */
  const onPick = (mark: MapMark | null, then?: () => void) => {
    const key = mark && markKey(mark);
    if (key === pickedKey) {
      edits.onStay();
      return then?.();
    }
    leave(() => {
      if (mapId === null || key === null) store.dispatch({ type: "clearPick" });
      else store.dispatch({ type: "pick", pick: { mapId, key } });
      then?.();
    });
  };
  const heldStatus = useRef<HTMLOutputElement>(null);
  const picked = shown?.marks.find((mark) => markKey(mark) === pickedKey);
  const canShow = picked?.record && schemas.some(({ id }) => id === picked.record?.schema_id);

  /** Changes to someone the map no longer shows. */
  const held = canShow || look.status === "loading" ? 0 : countFields(draft);

  /** The map can have hundreds of marks to tab through. */
  const skipMap = () => {
    const pickedRow = viewer.current?.querySelector<HTMLElement>(PICKED);
    (pickedRow ?? viewer.current?.querySelector<HTMLElement>(ROW))?.focus();
  };
  const skipBack = () => viewer.current?.querySelector<HTMLElement>(".crt-map-canvas")?.focus();
  const hasMarks = shown !== null && shown.marks.length > 0;
  const skip = {
    size: "sm",
    variant: "secondary",
    className: "crt-map-skip",
    onKeyDown: (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !picked) return;
      e.preventDefault();
      onPick(null);
    },
  } as const;

  const mapOptions = useMemo(
    () => (maps ?? []).map((m) => ({ value: m.id, label: m.label })),
    [maps],
  );
  const mapNames = useMemo(() => new Map((maps ?? []).map((m) => [m.id, m.label])), [maps]);

  const isTooLarge =
    art.status === "ready" &&
    Math.max(art.value.widthPx, art.value.heightPx) > MAX_LOOK_SIDE * METATILE_PX;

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
      onFocus={({ currentTarget, target }) => {
        // The editor keeps its own focus while it is there, and a list it opens isn't in here.
        const on = target.closest<HTMLElement>(".crt-map-editor") ?? target;
        const at = besides(currentTarget, on).indexOf(on);
        focused.current = currentTarget.contains(target) ? { on, at } : null;
      }}
      onBlur={({ target }) => {
        // Leaving the window also blurs, but keeps the focus here for when you come back.
        if (document.activeElement !== target) focused.current = null;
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
          <ToggleButton
            size="sm"
            pressed={follow === "whole"}
            disabled={!camera}
            onPressedChange={(on) => stage.current?.follow(on)}
          >
            Whole map
          </ToggleButton>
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
        </div>
      </div>

      {listError ? (
        <p className="wb-empty" role="alert">
          The map list can't be loaded: {listError}
        </p>
      ) : null}

      {listError && !mapId ? null : maps?.length === 0 ? (
        <p className="wb-empty">This version has no maps.</p>
      ) : art.status === "error" ? (
        <p className="wb-empty" role="alert">
          This map can't be loaded: {art.message}
        </p>
      ) : art.status === "loading" ? (
        <p className="wb-empty">Loading map…</p>
      ) : (
        <div className="crt-map-body">
          {hasMarks && (
            <Button {...skip} onClick={skipMap}>
              Skip to the list
            </Button>
          )}
          <MapStage
            key={mapId}
            ref={stage}
            mapId={mapId ?? ""}
            name={mapNames.get(mapId ?? "") ?? shown?.name ?? "this place"}
            image={art.value}
            look={shown}
            unread={look.status === "error"}
            source={{ client, projectId, rev }}
            pickedKey={pickedKey}
            store={store}
            onPick={onPick}
            onSquare={(_x, _y, under) => {
              // Empty ground keeps the pick, so a double click there can mean something else.
              const mark = nextMark(under, pickedKey);
              if (mark) onPick(mark);
            }}
          />
          {hasMarks && (
            <Button {...skip} onClick={skipBack}>
              Skip to the map
            </Button>
          )}
          <aside className="crt-map-sidebar">
            {shown && (
              <MapPeople
                look={shown}
                pickedKey={pickedKey}
                onPick={(mark, then) =>
                  onPick(mark, () => {
                    if (mark) stage.current?.reveal(mark);
                    then?.();
                  })
                }
                mapNames={mapNames}
                // The pressed button goes away, so the viewer takes its focus.
                onGoTo={(next) => openOther(next, () => viewer.current?.focus())}
                onOpenRecord={({ schema_id, id }) =>
                  onSelectLinkedEntity({ schemaId: schema_id, entityId: id, label: null })
                }
              />
            )}
            {canShow && picked?.record && (
              <MapEditor
                key={`${mapId} ${pickedKey}`}
                client={client}
                projectId={projectId}
                rev={rev}
                headRev={headRev}
                name={picked.name}
                person={picked.record}
                linked={picked.linked}
                schemas={schemas}
                capabilities={capabilities}
                draft={draft}
                discards={discards}
                store={store}
                edits={edits}
                onEscape={() => {
                  // The focused field goes away with the pick, so its row takes the focus.
                  const row = viewer.current?.querySelector<HTMLElement>(PICKED);
                  onPick(null, () => (row ?? viewer.current)?.focus());
                }}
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
    </section>
  );
}
