/** Simple drawn shapes that stand in for a game's pictures. No game's art. */

/** Shapes are drawn for this height, and scaled to their set's size. */
const DRAWN_FOR = 64;
interface Size {
  readonly width: number;
  readonly height: number;
}
const SQUARE: Size = { width: 64, height: 64 };
/** Not every game's pictures are square or large. */
const SIZES: Readonly<Record<string, Size>> = {
  figureheads: { width: 32, height: 48 },
  goods: { width: 16, height: 16 },
};
type Ink = readonly [red: number, green: number, blue: number];
/** What is at a dot, counted from the middle at the top. Null is clear. */
type Shape = (x: number, y: number) => Ink | null;

const OUTLINE: Ink = [24, 24, 32];
const PALE: Ink = [240, 236, 216];

/** A different colour for each number, at three depths. */
function inkOf(id: number, depth: number): Ink {
  const turn = id * 2.4;
  const part = (offset: number) => Math.round(depth * (0.62 + 0.38 * Math.cos(turn + offset)));
  return [part(0), part(2.1), part(4.2)];
}

const inOval = (x: number, y: number, [cx, cy, rx, ry]: readonly number[]) =>
  ((x - (cx ?? 0)) / (rx ?? 1)) ** 2 + ((y - (cy ?? 0)) / (ry ?? 1)) ** 2 <= 1;

/** A shield with one of four marks. */
const badge =
  (id: number): Shape =>
  (x, y) => {
    const across = Math.abs(x);
    const half = y < 34 ? 22 : 22 - ((y - 34) / 24) ** 2 * 22;
    if (y < 7 || y > 57 || across > half) return null;
    const down = Math.abs(y - 28);
    const marks = [across + down < 11, across < 4 || down < 4, inOval(x, y, [0, 28, 10, 10])];
    if (marks[id % 4] ?? (y < 28 && across < 12)) return PALE;
    return inkOf(id, x < 0 ? 230 : 180);
  };

/** A round animal with two ears, seen from the front. */
const beast =
  (id: number): Shape =>
  (x, y) => {
    const across = Math.abs(x);
    const ear = 5 + (id % 4) * 3;
    if (inOval(across, y, [6, 27, 2, 3])) return OUTLINE;
    if (inOval(x, y, [0, 45, 8, 9])) return PALE;
    if (inOval(x, y, [0, 28, 17, 14])) return inkOf(id, 230);
    if (inOval(across, y, [12, 17 - ear / 3, 5, ear])) return inkOf(id, 180);
    if (inOval(x, y, [0, 45, 19, 14]) || inOval(across, y, [12, 57, 7, 4])) return inkOf(id, 200);
    return null;
  };

function draw(shape: Shape, { width, height }: Size): Uint8Array {
  const rgba = new Uint8Array(width * height * 4);
  const dot = DRAWN_FOR / height;
  for (let row = 0; row < height; row++)
    for (let column = 0; column < width; column++) {
      const [x, y] = [(column - width / 2 + 0.5) * dot, row * dot];
      const ink = shape(x, y);
      if (!ink) continue;
      const beside = [shape(x - dot, y), shape(x + dot, y), shape(x, y - dot), shape(x, y + dot)];
      rgba.set([...(beside.includes(null) ? OUTLINE : ink), 255], (row * width + column) * 4);
    }
  return rgba;
}

/** The last badge can't be read, to see that it is left out. */
const UNREADABLE_BADGE = 27;

/** A reply laid out as the desktop's `rom_pictures` sends it. */
export function drawMadeUpPictures(set: string, ids: readonly number[]): ArrayBuffer {
  const pictures = ids.map((id) => {
    if (set === "badges" && id === UNREADABLE_BADGE) return new Uint8Array(4);
    const size = SIZES[set] ?? SQUARE;
    const shape = set === "badges" ? badge(id) : beast(id);
    return new Uint8Array([size.width, 0, size.height, 0, ...draw(shape, size)]);
  });
  const reply = new Uint8Array(pictures.reduce((sum, { length }) => sum + length, 0));
  let at = 0;
  for (const picture of pictures) {
    reply.set(picture, at);
    at += picture.length;
  }
  return reply.buffer;
}
