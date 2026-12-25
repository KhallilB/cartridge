import { Button, ToggleButton } from "@kb.ui/react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { SaveFooter } from "../inspector/SaveFooter";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import { resolveEditCapability } from "../inspector/model";
import type { MapGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import { type EntitySummary, parseEntitySearchResponse, parseErrorPayload } from "../ipc/contracts";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import { SearchableList } from "../outcome/ValueRow";
import type { RecordRef } from "../outcome/model";
import { useSlow } from "../outcome/useSlow";
import { isComposing } from "../shell/useShortcuts";
import type { EntitySelection } from "../state/studioStore";
import { formatVersionLabel } from "../ui/versionLabel";
import { HeldNotice, MapEditor, countFields } from "./MapEditor";
import { MapPeople, PickedMark } from "./MapPeople";
import { MapStage, type MapStageHandle } from "./MapStage";
import { ZOOM_MAX } from "./camera";
import { MAX_LOOK_SIDE, type MapMark, markKey, nextMark, refKey } from "./look";
import { mapLayout } from "./mapLayout";
import { METATILE_PX } from "./mapModel";
import { type MapStore, type Pick, useMapState } from "./mapStore";
import { isDrawnAlike, sidesOf } from "./place";
import { useMapView } from "./useMapLook";
import "./map.css";

const MAX_MAP_PAGES = 20;
const [ROW, MARK] = [".crt-map-event-item", ".crt-map-mark"];
const EDITOR = ".crt-map-editor, .crt-map-foot > *";
/** All the buttons on the map when `on` is one of those, or else the rows of the list. */
const besides = (viewer: Element, on: HTMLElement) => [
  ...viewer.querySelectorAll<HTMLElement>(on.matches(MARK) ? MARK : ROW),
];

/** Keeps everything in its place as the panel changes size, without drawing it all again. */
function layOut(body: HTMLElement | null) {
  if (!body) return;
  const place = () => {
    const [w, h] = [body.clientWidth, body.clientHeight];
    // A closed panel has no size, and opens again as it was.
    if (!w || !h) return;
    const { stage, editor } = mapLayout(w, h, false, true);
    body.dataset.editor = editor.x > 0 ? "beside" : "under";
    for (const [name, rect] of Object.entries({ stage, editor }))
      for (const [side, px] of Object.entries(rect))
        body.style.setProperty(`--crt-${name}-${side}`, `${px}px`);
  };
  place();
  if (typeof ResizeObserver === "undefined") return;
  const sizes = new ResizeObserver(place);
  sizes.observe(body);
  return () => sizes.disconnect();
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
}: MapViewerProps) {
  // All but the drag, which would draw everything again on each square.
  const mapId = useMapState(store, (state) => state.mapId);
  const pick = useMapState(store, (state) => state.pick);
  const follow = useMapState(store, (state) => state.follow);
  const view = useMapState(store, (state) => state.camera);
  const least = useMapState(store, (state) => state.least);
  const draft = useMapState(store, (state) => state.draft);
  const discards = useMapState(store, (state) => state.discards);
  const saved = useMapState(store, (state) => state.saved);
  const place = useMapState(store, (state) => state.place);
  const showing = useMapState(store, (state) => state.showing);
  const [maps, setMaps] = useState<readonly EntitySummary[] | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const viewer = useRef<HTMLElement>(null);
  /** What has focus in here, and which row of the list or button on the map it is, or -1. */
  const focused = useRef<{ readonly on: HTMLElement; readonly at: number }>(null);
  const stage = useRef<MapStageHandle>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const [foot, setFoot] = useState<HTMLElement | null>(null);
  const back = useRef<HTMLButtonElement>(null);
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
  }, [pickedKey]);

  const rowOf = (key: string | null) =>
    [...(viewer.current?.querySelectorAll<HTMLElement>(ROW) ?? [])].find(
      (row) => row.dataset.key === key,
    );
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
  const sides = useMemo(() => {
    const mark = read?.marks.find((mark) => markKey(mark) === pickedKey);
    return mark ? sidesOf(mark, place, draft, rev) : null;
  }, [read, pickedKey, place, draft, rev]);
  /** With whoever is picked as the side that is shown has them. */
  const shown = useMemo(() => {
    const side = sides?.[showing];
    const mark = side && read?.marks.find((mark) => markKey(mark) === markKey(side));
    if (!read || !mark || isDrawnAlike(mark, side)) return read;
    return { ...read, marks: read.marks.map((each) => (each === mark ? side : each)) };
  }, [read, sides, showing]);
  const canCompare = draft.length > 0 && sides !== null && !isDrawnAlike(sides.now, sides.after);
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
  const onPick = (mark: MapMark, bring = false) => {
    const key = markKey(mark);
    if (key === pickedKey) edits.onStay();
    else if (mapId !== null) goTo({ mapId, key, bring });
  };
  const goBack = () =>
    leave(() => {
      store.dispatch({ type: "clearPick" });
      returnTo.current = pickedKey;
    }, pickedKey);
  const heldStatus = useRef<HTMLOutputElement>(null);
  const picked = shown?.marks.find((mark) => markKey(mark) === pickedKey);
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

  /** Changes to someone the map no longer shows. */
  const held = canShow || look.status === "loading" ? 0 : countFields(draft);

  /** The map can have hundreds of marks to tab through. */
  const skipMap = () => (back.current ?? viewer.current?.querySelector<HTMLElement>(ROW))?.focus();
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
      onKeyDown={(e) => {
        // One step at a time: a list that is open, then the pick, then the panel.
        if (e.key !== "Escape" || !picked) return;
        // A button that is off refuses every key, but has no use for this one.
        const isOff = (e.target as Element).matches("[aria-disabled=true]");
        if (e.defaultPrevented && !isOff) return;
        // Held down, it is still the press that brought you here.
        if (e.repeat) return;
        e.preventDefault();
        goBack();
      }}
      onFocus={({ currentTarget, target }) => {
        // The editor keeps its own focus while it is there, and a list it opens isn't in here.
        const on = target.closest<HTMLElement>(EDITOR) ?? target;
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
        <div ref={layOut} className="crt-map-body">
          {hasMarks && (
            <Button {...skip} onClick={skipMap}>
              {picked ? "Skip to the editor" : "Skip to the list"}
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
            sides={sides}
            showing={showing}
            store={store}
            canMove={(mark) => editable && mark.kind === "person" && hasSchema(mark)}
            onPick={(mark) => (mark ? onPick(mark) : goBack())}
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
            <div ref={scroller} className="crt-map-scroll">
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
              {shown && !picked && (
                <MapPeople look={shown} mapNames={mapNames} onPick={(mark) => onPick(mark, true)} />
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
            <div ref={setFoot} className="crt-map-foot" />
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
