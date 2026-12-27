import { Button } from "@kb.ui/react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { PreviewRecord, RecordRef } from "../outcome/model";
import type { PictureSource } from "../outcome/usePictures";
import { ignoreHeld } from "../ui/ignoreHeld";
import { type Rect, around, changeRect, fitWhole, keepOnMap } from "./camera";
import { withSprite } from "./hit";
import type { MapLook } from "./look";
import { type DecodedMapImage, METATILE_PX } from "./mapModel";
import { composeScene, paintArt, paintMap, watchDensity } from "./paint";
import { sameSquare } from "./place";
import { SpriteSets, createSprites } from "./sprites";
import { readMapOnce } from "./useMapLook";
import { suggestionsOn } from "./useMapSuggestions";

const CLEAR: Rect = { x: 0, y: 0, w: 160, h: 96 };
/** Room for the outlines, and as close as it comes, so that some of the place is round them. */
const [PAD_PX, NEAREST] = [10, 1];

type Named = RecordRef & { readonly name: string };

export interface MapStillProps {
  /** The version the suggestion was made for. */
  readonly source: PictureSource & { readonly client: StudioClient };
  readonly map: Named;
  /** What the suggestion does to them, with whatever was adjusted. */
  readonly records: readonly PreviewRecord[];
  /** What it shows, in words. */
  readonly label: string;
  /** Missing once it can't be opened any more. */
  readonly onOpen?: (() => void) | undefined;
}

/** Who is on a map that can be drawn. On its own, or an effect would hold on to the map's art. */
async function readSmall(client: StudioClient, projectId: string, map: Named, rev: number) {
  const { art, look } = readMapOnce(client, projectId, map.id, rev);
  const { widthPx, heightPx } = await art;
  const [width, height] = [widthPx / METATILE_PX, heightPx / METATILE_PX];
  const empty: MapLook = { map, name: map.name, width, height, rows: [], marks: [] };
  // Without them it still says where someone goes.
  return look.catch(() => empty);
}

/** A small picture of what a suggestion does on one map. It is only drawn when that changes. */
export function MapStill({ source, map, records, label, onOpen }: MapStillProps) {
  const { client, projectId, rev } = source;
  const frame = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [isSeen, setSeen] = useState(typeof IntersectionObserver === "undefined");
  /** Not the map itself, which is large. It is read again for whatever is drawn later. */
  const [shown, setShown] = useState<MapLook | "failed" | null>(null);
  const [sprites] = useState(createSprites);

  useEffect(() => {
    if (isSeen || !frame.current) return;
    const watch = new IntersectionObserver((all) => {
      if (all.some(({ isIntersecting }) => isIntersecting)) setSeen(true);
    });
    watch.observe(frame.current);
    return () => watch.disconnect();
  }, [isSeen]);
  useEffect(() => {
    if (!isSeen) return;
    let isHere = true;
    readSmall(
      client,
      projectId,
      { schema_id: map.schema_id, id: map.id, name: map.name },
      rev,
    ).then(
      (look) => isHere && setShown(look),
      () => isHere && setShown("failed"),
    );
    return () => {
      isHere = false;
    };
  }, [isSeen, client, projectId, map.schema_id, map.id, map.name, rev]);

  const look = shown === "failed" ? null : shown;
  const suggested = useMemo(() => (look ? suggestionsOn(look, "", records) : []), [look, records]);
  const paint = (image: DecodedMapImage) => {
    if (!look || !canvas.current) return;
    const outlines = suggested.map((each, i) => ({
      ...each,
      sprite: sprites.peek(each.mark),
      by: 1,
      isBright: true,
      nth: suggested.slice(0, i).filter(({ mark }) => sameSquare(mark, each.mark)).length,
    }));
    const whole: Rect = { x: 0, y: 0, w: image.widthPx, h: image.heightPx };
    const area = outlines.reduce<Rect | null>((area, { from, to, mark, sprite }) => {
      const at = to ?? mark;
      const all = around(changeRect(from ?? at, at, []), withSprite(mark, sprite));
      return area ? around(area, all) : all;
    }, null);
    const near = fitWhole(area ?? whole, CLEAR, PAD_PX);
    const camera = { ...near, zoom: Math.min(NEAREST, near.zoom) };
    const scene = composeScene(paintArt(image), look, sprites.of(look.marks), undefined, undefined);
    const at = keepOnMap(camera, whole, CLEAR, area ? around(whole, area) : whole);
    const density = window.devicePixelRatio || 1;
    paintMap(canvas.current, scene, at, CLEAR, density, { suggested: outlines });
  };
  const latest = useRef(paint);
  useLayoutEffect(() => {
    latest.current = paint;
  });
  /** What it was last drawn for, as each render of the card has a new list of the same records. */
  const drawn = useRef<readonly unknown[]>([]);
  const draw = useCallback(() => {
    if (drawn.current.length === 0) return;
    const { art } = readMapOnce(client, projectId, map.id, rev);
    // One that can't be read again leaves what was drawn.
    art.then((image) => latest.current(image)).catch(() => {});
  }, [client, projectId, map.id, rev]);
  useLayoutEffect(() => {
    if (!look) return;
    // Its button goes away once it can't be opened, and another canvas starts empty.
    const next = [canvas.current, look, ...records];
    if (next.length === drawn.current.length && next.every((each, i) => each === drawn.current[i]))
      return;
    drawn.current = next;
    draw();
  });
  useEffect(() => watchDensity(draw), [draw]);

  if (shown === "failed") return null;
  const text = `${map.name}. ${label}`.trim();
  const picture = (
    <>
      <canvas ref={canvas} />
      <span className="crt-map-still-name">{map.name}</span>
    </>
  );
  return (
    <div ref={frame} className="crt-map-still">
      {onOpen ? (
        <Button
          type="button"
          variant="ghost"
          aria-label={`Show on map: ${text}`}
          onKeyDown={ignoreHeld}
          onClick={onOpen}
        >
          {picture}
        </Button>
      ) : (
        <div role="img" aria-label={text}>
          {picture}
        </div>
      )}
      {look && (
        <SpriteSets
          source={source}
          marks={[...look.marks, ...suggested.map(({ mark }) => mark)]}
          onRead={(set, pictures) => {
            if (sprites.read(set, pictures)) draw();
          }}
        />
      )}
    </div>
  );
}
