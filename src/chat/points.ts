import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema } from "../ipc/types";
import { type MapLook, isOn, refKey } from "../map/look";
import { MOST_POINTS, type MapPoint, pointMark, spotInWords } from "../map/points";
import { type Attachment, attachmentLabel, plainName } from "./context";

const NUMBERS = Array.from({ length: MOST_POINTS }, (_, i) => i + 1);

/** Which points there are, in order: those whose number is in the text, and those of the map alone.
 * The others are only known, so that a number which is pasted or undone still means the same. */
export const pointsInText = (text: string, points: readonly MapPoint[]): readonly MapPoint[] =>
  points
    .filter(({ n, isLoose }) => isLoose || text.includes(pointMark(n)))
    .sort((a, b) => a.n - b.n);

/** The lowest number not in the text, preferring one no known point has had in this message. */
export const freeNumber = (text: string, points: readonly MapPoint[]) => {
  const known = new Set(points.map(({ n }) => n));
  const fresh = NUMBERS.find((n) => !known.has(n) && !text.includes(pointMark(n)));
  if (fresh !== undefined) return fresh;
  const active = new Set(pointsInText(text, points).map(({ n }) => n));
  return NUMBERS.find((n) => !active.has(n) && !text.includes(pointMark(n))) ?? null;
};

/** What the agent gets for a point. */
export function pointToSend(point: MapPoint, schemas: readonly EntitySchema[]): Attachment {
  const { n, mapId, mapName, at, to, name, record } = point;
  if (!record) return { kind: "place", n, mapId, mapName, ...at, ...(to ? { to } : {}) };
  const { schema_id: schemaId, id: entityId } = record;
  const schemaLabel = schemas.find(({ id }) => id === schemaId)?.label ?? schemaId;
  const label = name ?? "";
  return { kind: "entity", n, schemaId, schemaLabel, entityId, label, at: { ...at, mapName } };
}

export interface CheckedPoints {
  readonly attachments: readonly Attachment[];
  readonly warnings: readonly string[];
}

/** Verifies every point against fresh map data: refreshes moved/renamed people and warns on gone ones. */
export async function checkPoints(
  points: readonly MapPoint[],
  schemas: readonly EntitySchema[],
  readMap: (mapId: string) => Promise<MapLook>,
): Promise<CheckedPoints> {
  const attachments: Attachment[] = [];
  const warnings: string[] = [];
  const looks = new Map<string, { readonly look: MapLook | null; readonly missing: boolean }>();
  const mapIds = [...new Set(points.map(({ mapId }) => mapId))];
  await Promise.all(
    mapIds.map(async (mapId) => {
      try {
        looks.set(mapId, { look: await readMap(mapId), missing: false });
      } catch (err) {
        const missing = parseErrorPayload(err).code === "NOT_FOUND";
        looks.set(mapId, { look: null, missing });
      }
    }),
  );
  for (const point of points) {
    const entry = looks.get(point.mapId) ?? { look: null, missing: true };
    const { look, missing } = entry;
    const label = point.name !== null ? plainName(point.name) : spotInWords(point);
    if (!look) {
      warnings.push(
        missing
          ? `${pointMark(point.n)} ${label} on ${plainName(point.mapName)} wasn't sent because that map is gone.`
          : `${pointMark(point.n)} ${label} on ${plainName(point.mapName)} couldn't be checked, so it wasn't sent.`,
      );
      continue;
    }
    if (point.record) {
      const target = refKey(point.record);
      const found = look.marks.find((mark) => mark.record && refKey(mark.record) === target);
      if (!found) {
        warnings.push(
          `${pointMark(point.n)} ${label} isn't on ${plainName(look.name)} any more, so it wasn't sent.`,
        );
        continue;
      }
      const fresh: MapPoint = {
        ...point,
        mapName: look.name,
        at: { x: found.x, y: found.y },
        name: found.name,
      };
      attachments.push(pointToSend(fresh, schemas));
      continue;
    }
    if (!isOn(look, point.at) || (point.to && !isOn(look, point.to))) {
      warnings.push(
        `${pointMark(point.n)} ${spotInWords(point)} isn't on ${plainName(look.name)} any more, so it wasn't sent.`,
      );
      continue;
    }
    attachments.push(pointToSend({ ...point, mapName: look.name }, schemas));
  }
  return { attachments, warnings };
}

/** The points of a second message under numbers that the first one doesn't have, and its text with
 * those. One for which no number is left is said in words. */
export function renumber(first: string, text: string, points: readonly MapPoint[]) {
  const said = new Map<string, string>();
  const kept: MapPoint[] = [];
  let taken = first + text;
  for (const point of pointsInText(text, points)) {
    const mark = pointMark(point.n);
    const n = first.includes(mark) ? freeNumber(taken, []) : point.n;
    if (n === null) {
      const who = point.name === null ? "" : `${plainName(point.name)}, `;
      const { mapId, mapName, at, to } = point;
      said.set(
        mark,
        `(${who}${attachmentLabel({ kind: "place", mapId, mapName, ...at, ...(to ? { to } : {}) })})`,
      );
      continue;
    }
    kept.push({ ...point, n });
    said.set(mark, pointMark(n));
    taken += pointMark(n);
  }
  return { points: kept, text: text.replace(/[①-⑨]/g, (mark) => said.get(mark) ?? mark) };
}

/** Puts `text` in place of a part of the box, as typing does, so the caret goes along. While the
 * box has the keyboard it can also be undone. */
export function typeOver(input: HTMLTextAreaElement, text: string, start: number, end: number) {
  input.setSelectionRange(start, end);
  const isTyped = document.activeElement === input && document.execCommand;
  if (isTyped && document.execCommand(text ? "insertText" : "delete", false, text)) return;
  input.setRangeText(text, start, end, "end");
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

const IN_WORD = /[\p{L}\p{N}]/u;
/** Writes a number at the caret, apart from a word on either side. */
export function typeNumber(input: HTMLTextAreaElement, n: number) {
  const { value, selectionStart: start, selectionEnd: end } = input;
  const [before, after] = [value.charAt(start - 1), value.charAt(end)].map((c) => IN_WORD.test(c));
  typeOver(input, `${before ? " " : ""}${pointMark(n)}${after ? " " : ""}`, start, end);
}

const shiftPos = (pos: number, from: number, to: number) =>
  pos <= from ? pos : pos <= to ? from : pos - (to - from);

/** Takes a number out of the text via typeOver so undo history stays intact. The caret stays. */
export function eraseNumber(input: HTMLTextAreaElement, n: number) {
  const mark = pointMark(n);
  if (!input.value.includes(mark)) return;
  const was = document.activeElement;
  let [start, end] = [input.selectionStart, input.selectionEnd];
  const dir = input.selectionDirection;
  const canFocus =
    was !== input && input.isConnected && !input.disabled && !input.closest("[hidden], [inert]");
  if (canFocus) input.focus({ preventScroll: true });
  for (let at = input.value.indexOf(mark); at >= 0; at = input.value.indexOf(mark)) {
    const before = input.value;
    const from = before.charAt(at - 1) === " " ? at - 1 : at;
    const to = at + mark.length;
    typeOver(input, "", from, to);
    start = shiftPos(start, from, to);
    end = shiftPos(end, from, to);
    if (input.value === before) break;
  }
  input.setSelectionRange(start, end, dir ?? undefined);
  if (canFocus) {
    if (was instanceof HTMLElement && was !== document.body && was.isConnected)
      was.focus({ preventScroll: true });
    else input.blur();
  }
}
