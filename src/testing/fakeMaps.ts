import type { MapLook, MapMark } from "../map/look";

const TILE_BYTES = 32;
const [FLOOR, WALL, MAT] = [0, 1, 2];

const bytes = (value: readonly number[]) => ({ kind: "bytes", value });
const solid = (colour: number) => new Array<number>(TILE_BYTES).fill(colour * 0x11);
/** A square drawn from one tile, with nothing over it. */
const square = (tile: number) => [0, 1, 2, 3].flatMap(() => [tile, 0]).concat(Array(8).fill(0));

/** Clean-room homebrew colours: floor, wall and doormat. */
const ART = {
  primary_tiles: bytes([...solid(0), ...solid(1), ...solid(2), ...solid(3)]),
  secondary_tiles: bytes([]),
  primary_metatiles: bytes([square(1), square(2), square(3)].flat()),
  secondary_metatiles: bytes([]),
  palettes_rgba: bytes(
    [0, 0, 0, 0, 84, 92, 104, 255, 38, 42, 50, 255, 146, 112, 70, 255].concat(Array(48).fill(0)),
  ),
};

const person = (id: string, name: string, x: number, y: number, more: Partial<MapMark> = {}) => ({
  kind: "person" as const,
  name,
  x,
  y,
  record: { schema_id: "people", id },
  leads_to: null,
  note: null,
  ...more,
});

const fixed = (kind: "door" | "sign", name: string, x: number, y: number, note: string) => ({
  kind,
  name,
  x,
  y,
  leads_to: null,
  note,
});

const door = (x: number, y: number, to: string, name: string): MapMark => ({
  ...fixed("door", "Door", x, y, `Goes to ${name}. Doors can't be changed yet.`),
  leads_to: to,
});

const look = (id: string, name: string, rows: string[], marks: MapMark[]): MapLook => ({
  map: { schema_id: "maps", id },
  name,
  width: rows[0]?.length ?? 0,
  height: rows.length,
  rows,
  marks,
});

/** Two people share a square, and one name is as long as a list ever has to show. */
const MAPS: readonly MapLook[] = [
  look(
    "lower",
    "Lower Stair",
    [
      "############",
      "#..........#",
      "#..##......#",
      "#..##......#",
      "#..........#",
      "#......##..#",
      "#..........#",
      "#####.######",
    ],
    [
      person("lower:1", "MOSS WARDEN", 2, 4, {
        linked: { schema_id: "enemies", id: "0" },
        reach: { squares: 4, directions: ["right"] },
      }),
      person("lower:2", "Keeper of the Lower Lantern Stair", 8, 3, {
        reach: { squares: 2, directions: ["down"] },
      }),
      person("lower:3", "Person 3", 8, 3),
      door(5, 7, "hold", "Hold"),
      fixed("sign", "Sign", 5, 2, "Signs can't be changed yet."),
    ],
  ),
  look(
    "hold",
    "Hold",
    ["######", "#....#", "#....#", "##.###"],
    [
      // The same fight as on the other map, which gives them both their name.
      person("hold:1", "MOSS WARDEN", 3, 1, {
        linked: { schema_id: "enemies", id: "0" },
        reach: { squares: 1, directions: ["down"] },
      }),
      door(2, 3, "lower", "Lower Stair"),
    ],
  ),
];

export const fakePeople = MAPS.flatMap(({ map, name: map_name, marks }) =>
  marks.flatMap(({ record, ...mark }) => (record ? [{ ...mark, record, map, map_name }] : [])),
);

export const fakeMapItems = MAPS.map(({ map, name }) => ({ id: map.id, label: name }));

export const fakeMapLook = (id: unknown) => MAPS.find(({ map }) => map.id === id) ?? null;

/** The same map as a record, which carries its art. */
export function fakeMapRecord(id: unknown) {
  const found = fakeMapLook(id);
  if (!found) return null;
  const isDoor = (x: number, y: number) =>
    found.marks.some((mark) => mark.kind === "door" && mark.x === x && mark.y === y);
  const grid = found.rows.flatMap((row, y) =>
    [...row].flatMap((c, x) => [isDoor(x, y) ? MAT : c === "#" ? WALL : FLOOR, 0]),
  );
  const fields = {
    width: { kind: "u32", value: found.width },
    height: { kind: "u32", value: found.height },
    metatile_grid: bytes(grid),
    ...ART,
  };
  return { schema_id: "maps", id: found.map.id, fields };
}
