/** Simple drawn shapes that stand in for a game's pictures. No game's art. */

const SIDE = 64;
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

function draw(shape: Shape): Uint8Array {
  const rgba = new Uint8Array(SIDE * SIDE * 4);
  for (let y = 0; y < SIDE; y++)
    for (let column = 0; column < SIDE; column++) {
      const x = column - SIDE / 2 + 0.5;
      const ink = shape(x, y);
      if (!ink) continue;
      const atEdge = !shape(x - 1, y) || !shape(x + 1, y) || !shape(x, y - 1) || !shape(x, y + 1);
      rgba.set([...(atEdge ? OUTLINE : ink), 255], (y * SIDE + column) * 4);
    }
  return rgba;
}

/** The last badge can't be read, to see that it is left out. */
const UNREADABLE_BADGE = 27;

/** A reply laid out as the desktop's `rom_pictures` sends it. */
export function drawMadeUpPictures(set: string, ids: readonly number[]): ArrayBuffer {
  const pictures = ids.map((id) => {
    if (set === "badges" && id === UNREADABLE_BADGE) return new Uint8Array(4);
    const side = [SIDE, 0];
    return new Uint8Array([...side, ...side, ...draw(set === "badges" ? badge(id) : beast(id))]);
  });
  const reply = new Uint8Array(pictures.reduce((sum, { length }) => sum + length, 0));
  let at = 0;
  for (const picture of pictures) {
    reply.set(picture, at);
    at += picture.length;
  }
  return reply.buffer;
}
