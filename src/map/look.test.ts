import { describe, expect, it } from "vitest";
import type { Direction } from "../outcome/model";
import { type MapLook, markKey, marksAt, nextMarkAt, parseMapLook, reachSquares } from "./look";

const person = (id: string, x: number, y: number) => ({
  kind: "person",
  name: `Person ${id}`,
  x,
  y,
  record: { schema_id: "people", id },
  linked: { schema_id: "duels", id: "4" },
  picture: { set: "walkers", id: 2, label: "Porter", field: "look" },
  reach: { squares: 3, directions: ["up", "left"] },
  leads_to: null,
  note: null,
});
const plain = { record: null, linked: null, picture: null, reach: null, leads_to: null };
const door = { ...plain, kind: "door", name: "Door", x: 0, y: 1, leads_to: "hold", note: "Goes." };
const sign = { ...plain, kind: "sign", name: "Sign", x: 1, y: 0, note: "Fixed." };

const reply = (change: object = {}) => ({
  project_id: "p-1",
  rev: 3,
  look: {
    map: { schema_id: "maps", id: "deck" },
    name: "Deck",
    width: 4,
    height: 2,
    rows: ["....", ".##."],
    marks: [person("1", 2, 1), person("2", 2, 1), door, sign],
    ...change,
  },
  window: { x: 0, y: 0, width: 4, height: 2 },
});

function lookOf(raw: unknown): MapLook {
  const parsed = parseMapLook(raw);
  if (!parsed.ok) throw new Error(parsed.error);
  return parsed.value.look;
}

describe("parseMapLook", () => {
  it("reads a map with everyone and everything on it", () => {
    const parsed = parseMapLook(reply());
    expect(parsed).toMatchObject({ ok: true, value: { project_id: "p-1", rev: 3 } });
    const { marks, ...look } = lookOf(reply());
    expect(look).toEqual({
      map: { schema_id: "maps", id: "deck" },
      name: "Deck",
      width: 4,
      height: 2,
      rows: ["....", ".##."],
    });
    expect(marks[0]).toEqual(person("1", 2, 1));
    expect(marks[2]).toMatchObject({ kind: "door", leads_to: "hold", note: "Goes." });
    expect(marks[2]?.record).toBeUndefined();
  });

  it.each([
    ["no look", { look: null }],
    ["a missing row", reply({ rows: ["...."] })],
    ["a short row", reply({ rows: ["....", "..."] })],
    ["an unknown square", reply({ rows: ["....", ".?.."] })],
    ["no size", reply({ width: 0, rows: ["", ""] })],
    ["a mark off the map", reply({ marks: [person("1", 4, 0)] })],
    ["an unknown kind", reply({ marks: [{ ...sign, kind: "cloud" }] })],
    ["a broken record", reply({ marks: [{ ...sign, record: { id: "1" } }] })],
    ["a broken door", reply({ marks: [{ ...door, leads_to: 4 }] })],
  ])("refuses %s", (_, raw) => {
    expect(parseMapLook(raw)).toEqual({ ok: false, error: "The answer couldn't be read" });
  });

  it("keeps marks on one square that differ, and one of two that say the same", () => {
    const attic = { ...door, leads_to: "attic" };
    const hiddenRoom = { ...sign, name: "Hidden room" };
    const look = lookOf(reply({ marks: [door, attic, door, sign, hiddenRoom, sign] }));
    expect(look.marks).toEqual(lookOf(reply({ marks: [door, attic, sign, hiddenRoom] })).marks);
    const first = nextMarkAt(look, 0, 1, null);
    const second = nextMarkAt(look, 0, 1, first && markKey(first));
    expect([first?.leads_to, second?.leads_to]).toEqual(["hold", "attic"]);
  });
});

describe("marks", () => {
  const look = parseMapLook(reply());
  const onMap = look.ok ? look.value.look : null;

  it("are known by their record, or else by what they say and where", () => {
    expect(lookOf(reply()).marks.map(markKey)).toEqual([
      "people#1",
      "people#2",
      "door@0,1/Door/hold",
      "sign@1,0/Sign/",
    ]);
  });

  it("are found by square", () => {
    expect(onMap && marksAt(onMap, 2, 1).map(markKey)).toEqual(["people#1", "people#2"]);
    expect(onMap && marksAt(onMap, 3, 0)).toEqual([]);
  });

  it("take turns when they share a square", () => {
    const next = (picked: string | null, x = 2, y = 1) => {
      const mark = nextMarkAt(lookOf(reply()), x, y, picked);
      return mark && markKey(mark);
    };
    expect(next(null)).toBe("people#1");
    expect(next("door@0,1/Door/hold")).toBe("people#1");
    expect(next("people#1")).toBe("people#2");
    expect(next("people#2")).toBe("people#1");
    expect(next("sign@1,0/Sign/", 1, 0)).toBe("sign@1,0/Sign/");
    expect(next("people#1", 3, 0)).toBeNull();
  });
});

describe("Sight", () => {
  const ground = (rows: string[]) =>
    lookOf(reply({ width: rows[0]?.length, height: rows.length, rows, marks: [] }));
  const sees = (look: MapLook, x: number, y: number, squares: number, ...ways: Direction[]) =>
    reachSquares(look, { x, y }, { squares, directions: ways }).map((at) => [at.x, at.y]);

  it("stops a sight line before a solid square", () => {
    const hall = ground(["...#...."]);
    expect(sees(hall, 0, 0, 6, "right")).toEqual([
      [1, 0],
      [2, 0],
    ]);
    // Next to a wall there is nothing to see, and nothing is seen past it.
    expect(sees(hall, 2, 0, 6, "right")).toEqual([]);
    expect(sees(hall, 5, 0, 6, "left")).toEqual([[4, 0]]);
  });

  it("stops at the map's edge, or sooner when that is as far as they see", () => {
    const room = ground(["....", "....", "...."]);
    expect(sees(room, 1, 1, 200, "up", "down", "left", "right")).toEqual([
      [1, 0],
      [1, 2],
      [0, 1],
      [2, 1],
      [3, 1],
    ]);
    expect(sees(room, 0, 0, 2, "right")).toEqual([
      [1, 0],
      [2, 0],
    ]);
    expect(sees(room, 0, 0, 0, "right")).toEqual([]);
  });
});
