import type { EntitySchema } from "../ipc/types";
import { MOST_POINTS, type MapPoint, pointMark } from "../map/points";
import { type Attachment, attachmentLabel, plainName } from "./context";

const NUMBERS = Array.from({ length: MOST_POINTS }, (_, i) => i + 1);

/** Which points there are, in order: those whose number is in the text, and those of the map alone.
 * The others are only known, so that a number which is pasted or undone still means the same. */
export const pointsInText = (text: string, points: readonly MapPoint[]): readonly MapPoint[] =>
  points
    .filter(({ n, isLoose }) => isLoose || text.includes(pointMark(n)))
    .sort((a, b) => a.n - b.n);

/** The lowest number that no point has and that isn't in the text. */
export const freeNumber = (text: string, points: readonly MapPoint[]) => {
  const taken = new Set(pointsInText(text, points).map(({ n }) => n));
  return NUMBERS.find((n) => !taken.has(n) && !text.includes(pointMark(n))) ?? null;
};

/** What the agent gets for a point. */
export function pointToSend(point: MapPoint, schemas: readonly EntitySchema[]): Attachment {
  const { n, mapId, mapName, at, name, record } = point;
  if (!record) return { kind: "place", n, mapId, mapName, ...at };
  const { schema_id: schemaId, id: entityId } = record;
  const schemaLabel = schemas.find(({ id }) => id === schemaId)?.label ?? schemaId;
  const label = name ?? "";
  return { kind: "entity", n, schemaId, schemaLabel, entityId, label, at: { ...at, mapName } };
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
      const { mapId, mapName, at } = point;
      said.set(mark, `(${who}${attachmentLabel({ kind: "place", mapId, mapName, ...at })})`);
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

/** Takes a number out of the text, each time with the space before it. The caret stays. */
export function eraseNumber(input: HTMLTextAreaElement, n: number) {
  const mark = pointMark(n);
  for (let at = input.value.indexOf(mark); at >= 0; at = input.value.indexOf(mark)) {
    const from = input.value.charAt(at - 1) === " " ? at - 1 : at;
    input.setRangeText("", from, at + mark.length, "preserve");
  }
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
