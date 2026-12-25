import { isCount, isObj } from "../inspector/model";
import type { ParseResult } from "../ipc/types";
import {
  type Direction,
  type OutcomePicture,
  type Reach,
  type RecordRef,
  each,
  isTextOrNull,
  optional,
  readPicture,
  readReach,
  readRef,
} from "../outcome/model";

const KINDS = ["person", "door", "sign", "item"] as const;
export type MarkKind = (typeof KINDS)[number];

/** The longest side of a map that can be read in one answer. */
export const MAX_LOOK_SIDE = 128;

export interface MapMark {
  readonly kind: MarkKind;
  readonly name: string;
  readonly x: number;
  readonly y: number;
  /** Missing when it is only shown and can't be changed. */
  readonly record?: RecordRef;
  /** The record behind this one, as a fight is behind a person. */
  readonly linked?: RecordRef;
  readonly picture?: OutcomePicture;
  readonly reach?: Reach;
  /** The map a door leads to. */
  readonly leads_to: string | null;
  /** What it is, for marks that can't be changed. */
  readonly note: string | null;
}

export interface MapLook {
  readonly map: RecordRef;
  readonly name: string;
  readonly width: number;
  readonly height: number;
  /** One text per row, one character per square: "." open, "#" solid. */
  readonly rows: readonly string[];
  readonly marks: readonly MapMark[];
}

/** Its record, or else all that tells it apart: two doors on one square can lead apart. */
export const markKey = ({ record, kind, x, y, name, leads_to }: MapMark): string =>
  record ? `${record.schema_id}#${record.id}` : `${kind}@${x},${y}/${name}/${leads_to ?? ""}`;

export const marksAt = (look: MapLook, x: number, y: number): readonly MapMark[] =>
  look.marks.filter((mark) => mark.x === x && mark.y === y);

/** Top to bottom, then left to right. Those on one square keep their order. */
export const inReadingOrder = (marks: readonly MapMark[]): readonly MapMark[] =>
  [...marks].sort((a, b) => a.y - b.y || a.x - b.x);

export type Square = Readonly<Record<"x" | "y", number>>;
const STEPS: Readonly<Record<Direction, readonly [dx: number, dy: number]>> = {
  up: [0, -1],
  down: [0, 1],
  left: [-1, 0],
  right: [1, 0],
};

/** What someone sees each way, up to the first solid square or the map's edge. */
export const reachSquares = (look: MapLook, at: Square, reach: Reach): readonly Square[] =>
  reach.directions.flatMap((direction) => {
    const [dx, dy] = STEPS[direction];
    const seen: Square[] = [];
    while (seen.length < reach.squares) {
      const far = seen.length + 1;
      const next = { x: at.x + dx * far, y: at.y + dy * far };
      if (look.rows[next.y]?.[next.x] !== ".") break;
      seen.push(next);
    }
    return seen;
  });

/** Who a click on a square picks: the first one there, or the one after whoever is picked. */
export function nextMarkAt(
  look: MapLook,
  x: number,
  y: number,
  picked: string | null,
): MapMark | null {
  const here = marksAt(look, x, y);
  const at = here.findIndex((mark) => markKey(mark) === picked);
  return here[(at + 1) % here.length] ?? null;
}

function readMark(raw: unknown): MapMark | null {
  if (!isObj(raw) || typeof raw.name !== "string" || !isCount(raw.x) || !isCount(raw.y))
    return null;
  const { name, x, y, leads_to = null, note = null } = raw;
  const kind = KINDS.find((known) => known === raw.kind);
  const record = optional(raw.record, readRef);
  const linked = optional(raw.linked, readRef);
  const picture = optional(raw.picture, readPicture);
  const reach = optional(raw.reach, readReach);
  if (!kind || record === null || linked === null || picture === null || reach === null)
    return null;
  if (!isTextOrNull(leads_to) || !isTextOrNull(note)) return null;
  return { kind, name, x, y, record, linked, picture, reach, leads_to, note };
}

function readLook(raw: unknown): MapLook | null {
  if (!isObj(raw) || typeof raw.name !== "string") return null;
  const { name, width, height } = raw;
  const map = readRef(raw.map);
  const rows = each(raw.rows, (row) => (typeof row === "string" ? row : null));
  const marks = each(raw.marks, readMark);
  if (!map || !rows || !marks || !isCount(width) || !isCount(height)) return null;
  const rowFits = (row: string) => row.length === width && /^[.#]+$/.test(row);
  if (height === 0 || rows.length !== height || !rows.every(rowFits)) return null;
  if (marks.some(({ x, y }) => x >= width || y >= height)) return null;
  // Marks with one key say the same, so the first stands for them all.
  const byKey = new Map([...marks].reverse().map((mark) => [markKey(mark), mark]));
  const distinct = marks.filter((mark) => byKey.get(markKey(mark)) === mark);
  return { map, name, width, height, rows, marks: distinct };
}

/** Reads a whole map. A part of one is refused, because its rows don't match its size. */
export function parseMapLook(
  raw: unknown,
): ParseResult<{ readonly project_id: string; readonly rev: number; readonly look: MapLook }> {
  const look = isObj(raw) ? readLook(raw.look) : null;
  if (!isObj(raw) || !look || typeof raw.project_id !== "string" || !isCount(raw.rev))
    return { ok: false, error: "The answer couldn't be read" };
  return { ok: true, value: { project_id: raw.project_id, rev: raw.rev, look } };
}
