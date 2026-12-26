import { Button } from "@kb.ui/react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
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

interface Shown {
  readonly image: DecodedMapImage;
  readonly look: MapLook;
}

export interface MapStillProps {
  /** The version the suggestion was made for. */
  readonly source: PictureSource & { readonly client: StudioClient };
  readonly map: RecordRef & { readonly name: string };
  /** What the suggestion does to them, with whatever was adjusted. */
  readonly records: readonly PreviewRecord[];
  /** What it shows, in words. */
  readonly label: string;
  /** Missing once it can't be opened any more. */
  readonly onOpen?: (() => void) | undefined;
}

/** A small picture of what a suggestion does on one map. It is only drawn when that changes. */
export function MapStill({ source, map, records, label, onOpen }: MapStillProps) {
  const { client, projectId, rev } = source;
  const frame = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [isSeen, setSeen] = useState(typeof IntersectionObserver === "undefined");
  const [shown, setShown] = useState<Shown | "failed" | null>(null);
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
    const { art, look } = readMapOnce(client, projectId, map.id, rev);
    const read = async (): Promise<Shown> => {
      const image = await art;
      const [width, height] = [image.widthPx / METATILE_PX, image.heightPx / METATILE_PX];
      const ref = { schema_id: map.schema_id, id: map.id };
      const empty: MapLook = { map: ref, name: map.name, width, height, rows: [], marks: [] };
      // Without them it still says where someone goes.
      return { image, look: await look.catch(() => empty) };
    };
    read().then(
      (now) => isHere && setShown(now),
      () => isHere && setShown("failed"),
    );
    return () => {
      isHere = false;
    };
  }, [isSeen, client, projectId, map.schema_id, map.id, map.name, rev]);

  const now = shown === "failed" ? null : shown;
  const suggested = useMemo(
    () => (now ? suggestionsOn(now.look, "", records) : []),
    [now, records],
  );
  const draw = () => {
    if (!now || !canvas.current) return;
    const { image, look } = now;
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
  const latest = useRef(draw);
  useLayoutEffect(() => {
    latest.current = draw;
  });
  /** What it was last drawn for, as each render of the card has a new list of the same records. */
  const drawn = useRef<readonly unknown[]>([]);
  useLayoutEffect(() => {
    const next = [now, ...records];
    if (next.length === drawn.current.length && next.every((each, i) => each === drawn.current[i]))
      return;
    drawn.current = next;
    latest.current();
  });
  useEffect(() => watchDensity(() => latest.current()), []);

  if (shown === "failed") return null;
  const text = `${map.name}. ${label}`;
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
      {now && (
        <SpriteSets
          source={source}
          marks={[...now.look.marks, ...suggested.map(({ mark }) => mark)]}
          onRead={(set, pictures) => {
            if (sprites.read(set, pictures)) latest.current();
          }}
        />
      )}
    </div>
  );
}
