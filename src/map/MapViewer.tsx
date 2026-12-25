import { Button } from "@kb.ui/react";
import {
  type KeyboardEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { parseEntityGetBatchResponse, parseEntityGetResponse } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import {
  type EntitySchema,
  type EntitySummary,
  parseEntitySearchResponse,
  parseErrorPayload,
} from "../ipc/contracts";
import { SearchableList } from "../outcome/ValueRow";
import type { EntitySelection } from "../state/studioStore";
import { formatVersionLabel } from "../ui/versionLabel";
import { MapCanvas } from "./MapCanvas";
import {
  type DecodedMap,
  type MapEventMarker,
  decodeMapRgba,
  formatScriptRef,
  linkTarget,
  loadMapSnapshot,
} from "./mapModel";
import { MAX_SCALE, MIN_SCALE, type MapStore } from "./mapStore";
import "./map.css";

const MAX_MAP_PAGES = 20;
const EMPTY_SCHEMAS: readonly EntitySchema[] = [];

export interface MapViewerProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly schemas?: readonly EntitySchema[];
  /** Held by the owner, since this viewer unmounts whenever its tab is left. */
  readonly store: MapStore;
  readonly onSelectLinkedEntity: (selection: EntitySelection) => void;
}

type ViewerState =
  | { readonly status: "loading" }
  | { readonly status: "error"; readonly message: string }
  | {
      readonly status: "ready";
      readonly rev: number;
      readonly map: DecodedMap;
      readonly events: readonly MapEventMarker[];
    };

export function MapViewer({
  client,
  projectId,
  headRev,
  schemas = EMPTY_SCHEMAS,
  store,
  onSelectLinkedEntity,
}: MapViewerProps) {
  const [maps, setMaps] = useState<readonly EntitySummary[] | null>(null);
  const {
    mapId: selectedMapId,
    scale,
    pick,
  } = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const selectedEventId = pick?.key ?? null;
  const [viewer, setViewer] = useState<ViewerState>({ status: "loading" });
  const [listError, setListError] = useState<string | null>(null);
  const itemRefs = useRef<Map<string, HTMLButtonElement>>(new Map());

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

  const hasMapEvents = schemas.some((s) => s.id === "map_events");

  useEffect(() => {
    if (!selectedMapId) return setViewer({ status: "loading" });
    const load = new AbortController();
    setViewer((prev) =>
      prev.status === "ready" && prev.map.id === selectedMapId ? prev : { status: "loading" },
    );

    void loadMapSnapshot(
      client.invokeCommand,
      parseEntityGetResponse,
      parseEntityGetBatchResponse,
      parseEntitySearchResponse,
      projectId,
      selectedMapId,
      headRev,
      hasMapEvents,
      load.signal,
    )
      .then((snap) => {
        if (!load.signal.aborted) setViewer({ status: "ready", rev: headRev, ...snap });
      })
      .catch((err) => {
        if (!load.signal.aborted)
          setViewer({ status: "error", message: parseErrorPayload(err).message });
      });
    return () => load.abort();
  }, [client, hasMapEvents, headRev, projectId, selectedMapId]);

  const decoded = useMemo(
    () => (viewer.status === "ready" ? decodeMapRgba(viewer.map) : null),
    [viewer],
  );

  const selectedEvent =
    viewer.status === "ready"
      ? (viewer.events.find((e) => e.id === selectedEventId) ?? null)
      : null;

  const linkSchema = linkTarget(schemas);
  const linkedId = selectedEvent?.linkedTrainerId;
  const linkedLabel = (entityId: string | null) => {
    if (!linkSchema || !entityId) return "None";
    const name = schemas.find((s) => s.id === linkSchema)?.label ?? linkSchema;
    return `${name} ${entityId}`;
  };

  const mapOptions = useMemo(
    () => (maps ?? []).map((m) => ({ value: m.id, label: m.label })),
    [maps],
  );

  const selectEvent = (ev: MapEventMarker | null) =>
    store.dispatch(
      ev ? { type: "pick", pick: { mapId: ev.mapId, key: ev.id } } : { type: "clearPick" },
    );

  const handleListKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    if (viewer.status !== "ready" || viewer.events.length === 0) return;
    if (e.key === "Escape" && selectedEvent) {
      e.preventDefault();
      return selectEvent(null);
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const focused = viewer.events.findIndex(
      (ev) => itemRefs.current.get(ev.id) === document.activeElement,
    );
    const idx = focused >= 0 ? focused : viewer.events.findIndex((ev) => ev.id === selectedEventId);
    const nextIdx =
      e.key === "ArrowDown"
        ? Math.min(viewer.events.length - 1, idx + 1)
        : Math.max(0, idx <= 0 ? 0 : idx - 1);
    const next = viewer.events[nextIdx];
    if (!next) return;
    selectEvent(next);
    const el = itemRefs.current.get(next.id);
    el?.focus();
    el?.scrollIntoView?.({ block: "nearest" });
  };

  const revLabel = formatVersionLabel(viewer.status === "ready" ? viewer.rev : headRev);

  return (
    <section className="crt-map-viewer" aria-label="Map viewer">
      <div className="crt-map-toolbar">
        <SearchableList
          label="Map"
          options={mapOptions}
          value={selectedMapId ?? ""}
          onPick={(mapId) => store.dispatch({ type: "openMap", mapId })}
        />
        <div className="crt-map-zoom">
          <span className="wb-palette-meta crt-voice-counts">
            {revLabel} · {scale}x
          </span>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom out"
            disabled={scale <= MIN_SCALE}
            onClick={() => store.dispatch({ type: "zoom", by: -1 })}
          >
            −
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom in"
            disabled={scale >= MAX_SCALE}
            onClick={() => store.dispatch({ type: "zoom", by: 1 })}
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

      {listError && !selectedMapId ? null : maps?.length === 0 ? (
        <p className="wb-empty">This version has no maps.</p>
      ) : viewer.status === "error" ? (
        <p className="wb-empty" role="alert">
          This map can't be loaded: {viewer.message}
        </p>
      ) : viewer.status === "loading" || !decoded ? (
        <p className="wb-empty">Loading map…</p>
      ) : !decoded.ok ? (
        <p className="wb-empty" role="alert">
          This map can't be drawn: {decoded.error}
        </p>
      ) : (
        <div className="crt-map-body">
          <div className="crt-map-stage">
            <MapCanvas
              mapId={viewer.map.id}
              image={decoded.value}
              events={viewer.events}
              selectedEventId={selectedEventId}
              scale={scale}
              onSelectEvent={selectEvent}
            />
          </div>
          <aside className="crt-map-sidebar">
            <h3 className="crt-map-heading crt-voice-names">Events ({viewer.events.length})</h3>
            <ul
              aria-label="Map events"
              className="crt-map-event-list"
              onKeyDown={handleListKeyDown}
            >
              {viewer.events.map((ev) => {
                const selected = ev.id === selectedEventId;
                return (
                  <li key={ev.id}>
                    <button
                      type="button"
                      ref={(el) => {
                        if (el) itemRefs.current.set(ev.id, el);
                        else itemRefs.current.delete(ev.id);
                      }}
                      aria-pressed={selected}
                      className={selected ? "crt-map-event-item is-selected" : "crt-map-event-item"}
                      onClick={() => selectEvent(ev)}
                    >
                      <span className="crt-voice-names">NPC #{ev.localId}</span>
                      <span className="wb-palette-meta crt-voice-counts">
                        ({ev.x}, {ev.y})
                        {ev.linkedTrainerId ? ` · ${linkedLabel(ev.linkedTrainerId)}` : ""}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
            {selectedEvent && (
              <dl className="crt-map-meta crt-voice-counts">
                <dt>Script</dt>
                <dd>{formatScriptRef(selectedEvent.scriptOffset, selectedEvent.scriptPtr)}</dd>
                <dt>Linked record</dt>
                <dd>{linkedLabel(selectedEvent.linkedTrainerId)}</dd>
              </dl>
            )}
            {linkSchema && linkedId && (
              <Button
                size="sm"
                variant="secondary"
                onClick={() =>
                  onSelectLinkedEntity({
                    schemaId: linkSchema,
                    entityId: linkedId,
                    label: linkedLabel(linkedId),
                  })
                }
              >
                Open linked record
              </Button>
            )}
          </aside>
        </div>
      )}
    </section>
  );
}
