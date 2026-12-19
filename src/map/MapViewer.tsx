import { Button } from "@kb.ui/react";
import { type KeyboardEvent, useEffect, useMemo, useRef, useState } from "react";
import { parseEntityGetResponse } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { type EntitySummary, parseEntitySearchResponse, parseErrorPayload } from "../ipc/contracts";
import type { EntitySelection } from "../state/studioStore";
import { MapCanvas } from "./MapCanvas";
import {
  type DecodedMap,
  type MapEventMarker,
  decodeMapRgba,
  formatScriptRef,
  loadMapSnapshot,
} from "./mapModel";
import "./map.css";

const MIN_SCALE = 1;
const MAX_SCALE = 4;

export interface MapViewerProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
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

export function MapViewer({ client, projectId, headRev, onSelectLinkedEntity }: MapViewerProps) {
  const [maps, setMaps] = useState<readonly EntitySummary[]>([]);
  const [selectedMapId, setSelectedMapId] = useState<string | null>(null);
  const [selectedEventId, setSelectedEventId] = useState<string | null>(null);
  const [scale, setScale] = useState(2);
  const [viewer, setViewer] = useState<ViewerState>({ status: "loading" });
  const itemRefs = useRef<Map<string, HTMLButtonElement>>(new Map());

  useEffect(() => {
    let active = true;
    void client
      .invokeCommand("entity_search", {
        project_id: projectId,
        schema_id: "maps",
        rev: headRev,
        offset: 0,
        limit: 50,
      })
      .then((raw) => {
        if (!active) return;
        const parsed = parseEntitySearchResponse(raw);
        if (!parsed.ok) {
          setViewer({ status: "error", message: parsed.error });
          return;
        }
        setMaps(parsed.value.items);
        setSelectedMapId((prev) =>
          prev && parsed.value.items.some((m) => m.id === prev)
            ? prev
            : (parsed.value.items[0]?.id ?? null),
        );
      })
      .catch((err) => {
        if (active) setViewer({ status: "error", message: parseErrorPayload(err).message });
      });
    return () => {
      active = false;
    };
  }, [client, headRev, projectId]);

  useEffect(() => {
    if (!selectedMapId) return;
    let active = true;
    setViewer((prev) => (prev.status === "ready" ? prev : { status: "loading" }));

    void loadMapSnapshot(
      client.invokeCommand,
      parseEntityGetResponse,
      parseEntitySearchResponse,
      projectId,
      selectedMapId,
      headRev,
    )
      .then((snap) => {
        if (active) setViewer({ status: "ready", rev: headRev, ...snap });
      })
      .catch((err) => {
        if (active) setViewer({ status: "error", message: parseErrorPayload(err).message });
      });
    return () => {
      active = false;
    };
  }, [client, headRev, projectId, selectedMapId]);

  const decoded = useMemo(
    () => (viewer.status === "ready" ? decodeMapRgba(viewer.map) : null),
    [viewer],
  );

  const selectedEvent =
    viewer.status === "ready"
      ? (viewer.events.find((e) => e.id === selectedEventId) ?? null)
      : null;

  const activateEvent = (ev: MapEventMarker | null) => {
    setSelectedEventId(ev?.id ?? null);
    if (ev?.linkedTrainerId && ev.linkedTrainerSchema) {
      onSelectLinkedEntity({
        schemaId: ev.linkedTrainerSchema,
        entityId: ev.linkedTrainerId,
        label: `Trainer ${ev.linkedTrainerId}`,
      });
    }
  };

  const handleListKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    if (viewer.status !== "ready" || viewer.events.length === 0) return;
    const idx = viewer.events.findIndex((ev) => ev.id === selectedEventId);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const nextIdx =
        e.key === "ArrowDown"
          ? Math.min(viewer.events.length - 1, idx + 1)
          : Math.max(0, idx <= 0 ? 0 : idx - 1);
      const next = viewer.events[nextIdx];
      if (!next) return;
      setSelectedEventId(next.id);
      const el = itemRefs.current.get(next.id);
      el?.focus();
      el?.scrollIntoView?.({ block: "nearest" });
    } else if (e.key === "Enter" && idx >= 0) {
      e.preventDefault();
      activateEvent(viewer.events[idx] ?? null);
    }
  };

  if (viewer.status === "error") {
    return (
      <p className="wb-empty" role="alert">
        Failed to load map: {viewer.message}
      </p>
    );
  }
  if (viewer.status === "loading" || !decoded) {
    return <p className="wb-empty">Loading map…</p>;
  }
  if (!decoded.ok) {
    return (
      <p className="wb-empty" role="alert">
        Map decode error: {decoded.error}
      </p>
    );
  }

  return (
    <section className="crt-map-viewer" aria-label="Map viewer">
      <div className="crt-map-toolbar">
        <label className="crt-map-picker crt-voice-reads">
          <span>Map</span>
          <select
            value={selectedMapId ?? ""}
            onChange={(e) => {
              setSelectedEventId(null);
              setSelectedMapId(e.target.value || null);
            }}
          >
            {maps.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </select>
        </label>
        <div className="crt-map-zoom">
          <span className="wb-palette-meta crt-voice-counts">
            r{viewer.rev} · {scale}x
          </span>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom out"
            disabled={scale <= MIN_SCALE}
            onClick={() => setScale((s) => Math.max(MIN_SCALE, s - 1))}
          >
            −
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Zoom in"
            disabled={scale >= MAX_SCALE}
            onClick={() => setScale((s) => Math.min(MAX_SCALE, s + 1))}
          >
            +
          </Button>
        </div>
      </div>

      <div className="crt-map-body">
        <div className="crt-map-stage">
          <MapCanvas
            mapId={viewer.map.id}
            image={decoded.value}
            events={viewer.events}
            selectedEventId={selectedEventId}
            scale={scale}
            onSelectEvent={activateEvent}
          />
        </div>

        <aside className="crt-map-sidebar">
          <h3 className="crt-map-heading crt-voice-names">Events ({viewer.events.length})</h3>
          <ul aria-label="Map events" className="crt-map-event-list" onKeyDown={handleListKeyDown}>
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
                    onClick={() => activateEvent(ev)}
                  >
                    <span className="crt-voice-names">NPC #{ev.localId}</span>
                    <span className="wb-palette-meta crt-voice-counts">
                      ({ev.x}, {ev.y}){ev.linkedTrainerId ? ` · Trainer ${ev.linkedTrainerId}` : ""}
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
              <dt>Linked Trainer</dt>
              <dd>
                {selectedEvent.linkedTrainerId
                  ? `Trainer ${selectedEvent.linkedTrainerId}`
                  : "None"}
              </dd>
            </dl>
          )}
        </aside>
      </div>
    </section>
  );
}
