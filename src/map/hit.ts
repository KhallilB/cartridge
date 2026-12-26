import { type Rect, around, grow, squareRect } from "./camera";
import type { MapMark, Square } from "./look";
import { METATILE_PX } from "./mapModel";

type Size = Readonly<Record<"width" | "height", number>>;
export type SpriteSizes = ReadonlyMap<MapMark, Size>;

/** Where a sprite is painted, in the map's own pixels: on the bottom of its square, in the middle. */
export const spriteRect = ({ x, y }: Square, { width, height }: Size): Rect => ({
  x: x * METATILE_PX + Math.round((METATILE_PX - width) / 2),
  y: (y + 1) * METATILE_PX - height,
  w: width,
  h: height,
});

/** The square of someone who looks like this, together with their sprite. */
export const withSprite = (mark: MapMark, sprite: Size | undefined): Rect =>
  sprite ? around(squareRect(mark), spriteRect(mark, sprite)) : squareRect(mark);
/** A mark's square together with its sprite. */
export const markRect = (mark: MapMark, sprites: SpriteSizes) =>
  withSprite(mark, sprites.get(mark));

/** A door, a sign or an item is painted smaller than its square, with people around it. */
export const placeRect = (mark: Square): Rect => grow(squareRect(mark), -METATILE_PX / 4);

/** Room for a sprite that is still being read, in the map's own pixels each way. */
export const SPRITE_ROOM = 64;
const UNREAD: Size = { width: SPRITE_ROOM, height: SPRITE_ROOM };
/** All that the marks cover, or null without any. A head can stick out past the map. */
export const marksArea = (
  marks: readonly MapMark[],
  sprites: SpriteSizes,
  waits: (mark: MapMark) => boolean,
) =>
  marks.reduce<Rect | null>((area, mark) => {
    const rect = withSprite(mark, sprites.get(mark) ?? (waits(mark) ? UNREAD : undefined));
    return area ? around(area, rect) : rect;
  }, null);

export const isIn = ({ x, y, w, h }: Rect, at: Square) =>
  at.x >= x && at.x < x + w && at.y >= y && at.y < y + h;

/** Who is painted at a point of the map, the top one first, or else who that square belongs to.
 * `marks` go from the bottom up, whoever is picked, so that clicks go round in one order. */
export function marksUnder(
  marks: readonly MapMark[],
  sprites: SpriteSizes,
  at: Square,
  /** Where someone is painted, who can be on the way to their square. */
  placeOf: (mark: MapMark) => Square = (mark) => mark,
) {
  const painted = (mark: MapMark) => {
    const [sprite, place] = [sprites.get(mark), placeOf(mark)];
    if (mark.kind !== "person") return isIn(placeRect(place), at);
    return isIn(sprite ? spriteRect(place, sprite) : squareRect(place), at);
  };
  const found = marks.filter(painted);
  const under = found.length > 0 ? found : marks.filter((mark) => isIn(squareRect(mark), at));
  return under.reverse();
}
