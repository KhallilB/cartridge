import type { RecordEdit } from "../approvals/model";
import { type FieldValue, resolveIntBounds, withLimit } from "../inspector/model";
import type { EntitySchema } from "../ipc/types";
import { type PreviewRecord, type RecordRef, isStillThere, numberIn } from "../outcome/model";
import { fieldsFor, mergeEdit } from "./draftEdits";
import { type MapLook, type MapMark, type Square, markKey, refKey } from "./look";

type Edits = readonly RecordEdit[];
type Fields = RecordEdit["fields"];

/** What the map can light of whoever is picked: their square and path, their sight, or them. */
export type Lit = "place" | "sight" | "look";
/** Which of their values the map shows, and as what. */
export function lightsOf(answer: PreviewRecord): ReadonlyMap<string, Lit> {
  const { record, outcome } = answer.before;
  const place = outcome?.place;
  const parts: readonly (readonly [string | null | undefined, Lit])[] = [
    [place?.x_field, "place"],
    [place?.y_field, "place"],
    [place?.reach_field, "sight"],
    [outcome?.main.picture?.field, "look"],
  ];
  return new Map(
    parts.flatMap(([field, lit]) =>
      field && Object.hasOwn(record.fields, field) && isStillThere(answer, field)
        ? [[field, lit] as const]
        : [],
    ),
  );
}

/** The value that holds one half of a place, and the numbers it can be. */
export interface PlaceValue {
  readonly field: string;
  /** What is there without the draft, which is no change. */
  readonly base: FieldValue;
  readonly min: number;
  readonly max: number;
}

/** Which values say where whoever is picked stands. */
export interface Place {
  readonly rev: number;
  readonly ref: RecordRef;
  readonly x: PlaceValue;
  readonly y: PlaceValue;
  /** For a moment, or because nothing in this game can be changed. */
  readonly locked: boolean;
  /** What the changes come to, as far as is known. Missing without any. */
  readonly changed?: Pick<PreviewRecord, "before" | "after">;
  /** Which of those changes were taken back since that was worked out. */
  readonly undone?: Undone;
}
/** The part of it that says which squares they may stand on. */
export type Room = Pick<Place, "ref" | "x" | "y">;
type Undone = Readonly<Record<"sight" | "look", boolean>>;

/** Reads it from a preview. Null when it isn't known, or can't be changed. */
export function readPlace(
  { schema_id, entity_id, before }: PreviewRecord,
  { fields }: EntitySchema,
  { width, height }: Pick<MapLook, "width" | "height">,
): Room | null {
  const place = before.outcome?.place;
  const read = (name: string | undefined, at: number | undefined, size: number) => {
    const field = fields.find((each) => each.name === name);
    const base = name === undefined ? undefined : before.record.fields[name];
    const bounds = field && resolveIntBounds(withLimit(field, before.limits[field.name]));
    if (!field || !base || !bounds || field.constraints.readonly) return null;
    // The value must be the square itself, or writing another would put them somewhere else.
    if (numberIn(base) !== at) return null;
    // Nobody leaves the map, also where a value could hold more than that.
    const [min, max] = [Math.max(0, bounds.min), Math.min(size - 1, bounds.max)];
    return min <= max ? { field: field.name, base, min, max } : null;
  };
  const [x, y] = [read(place?.x_field, place?.x, width), read(place?.y_field, place?.y, height)];
  return x && y ? { ref: { schema_id, id: entity_id }, x, y } : null;
}

const within = ({ min, max }: PlaceValue, at: number) => Math.min(max, Math.max(min, at));
/** The nearest square they may stand on. */
export const nearest = ({ x, y }: Room, to: Square): Square => ({
  x: within(x, to.x),
  y: within(y, to.y),
});

export const sameSquare = (a: Square, b: Square) => a.x === b.x && a.y === b.y;

/** Where the draft puts them. A number that is no place, such as one half typed, moves nobody. */
export function standsAt(place: Room, draft: Edits, home?: Square): Square {
  const fields = fieldsFor(draft, place.ref);
  const read = (value: PlaceValue, from: number | undefined) => {
    const typed = numberIn(fields[value.field]);
    const isPlace = typed !== null && typed === within(value, typed);
    return isPlace ? typed : (from ?? numberIn(value.base) ?? 0);
  };
  return { x: read(place.x, home?.x), y: read(place.y, home?.y) };
}

const differs = (a: unknown, b: unknown) => JSON.stringify(a ?? null) !== JSON.stringify(b ?? null);

/** Someone on another square, with the sight and the look their changes give them, if they do. */
export function changedMark(
  mark: MapMark,
  to: Square,
  { changed, undone }: Pick<Place, "changed" | "undone">,
): MapMark {
  const [was, is] = [changed?.before.outcome, changed?.after?.outcome];
  if (!was || !is) return { ...mark, ...to };
  const [old, now] = [was.main.picture, is.main.picture];
  // The picture of a record can be another one than its sprite on the map.
  const isSprite = old?.set === mark.picture?.set;
  const picture =
    isSprite && !undone?.look && differs(old, now) ? (now ?? undefined) : mark.picture;
  const seesOther = !undone?.sight && differs(was.place?.reach, is.place?.reach);
  return {
    ...mark,
    ...to,
    picture,
    reach: seesOther ? (is.place?.reach ?? undefined) : mark.reach,
  };
}

/** Which changes in an answer were taken back since. The rest of it still holds. */
export function takenBack({ edits, before }: PreviewRecord, asked: Fields): Undone {
  const isGone = (field: string | null | undefined) =>
    Boolean(field && Object.hasOwn(edits, field) && !Object.hasOwn(asked, field));
  const { place, main } = before.outcome ?? {};
  return { sight: isGone(place?.reach_field), look: isGone(main?.picture?.field) };
}

/** Whoever is picked as the game has them, and as your changes do. */
export type Sides = Readonly<Record<"now" | "after", MapMark>>;
/** `mark` is from version `rev`, which their record may not have been read from yet. */
export function sidesOf(
  mark: MapMark,
  place: Place | null | undefined,
  draft: Edits,
  rev: number,
): Sides {
  if (!place || refKey(place.ref) !== markKey(mark)) return { now: mark, after: mark };
  const home = standsAt(place, [], place.rev === rev ? undefined : mark);
  const after = changedMark(mark, standsAt(place, draft, home), place);
  return { now: { ...mark, ...home }, after };
}

const drawnAs = ({ x, y, reach, picture }: MapMark) =>
  JSON.stringify([x, y, reach, picture?.set, picture?.id]);
export const isDrawnAlike = (a: MapMark, b: MapMark) => drawnAs(a) === drawnAs(b);

/** A square as the two values that say it. */
export const placeFields = ({ x, y }: Room, to: Square): Fields => ({
  [x.field]: { ...x.base, value: to.x } as FieldValue,
  [y.field]: { ...y.base, value: to.y } as FieldValue,
});

/** Where a suggestion puts them by now. A value that isn't in it is as in the game. */
export function putAt({ ref, x, y }: Room, edits: Edits, last: Square): Square {
  const fields = { [x.field]: x.base, [y.field]: y.base, ...fieldsFor(edits, ref) };
  return standsAt({ ref, x, y }, [{ schemaId: ref.schema_id, entityId: ref.id, fields }], last);
}

/** The draft with them on another square, which is no change if they are back where they were. */
export function moveTo(draft: Edits, place: Place, to: Square): Edits {
  const fields = placeFields(place, to);
  return [place.x, place.y].reduce((edits, { field, base }) => {
    const value = fields[field];
    return value ? mergeEdit(edits, place.ref, field, value, base) : edits;
  }, draft);
}

export const inWords = ({ x, y }: Square) => `${x} across, ${y} down`;

/** What is on a square that someone may not want to stand on. */
export function groundAt({ rows, marks }: MapLook, at: Square): readonly string[] {
  const isDoor = (mark: MapMark) => mark.kind === "door" && sameSquare(mark, at);
  return [
    ...(rows[at.y]?.[at.x] === "#" ? ["solid square"] : []),
    ...(marks.some(isDoor) ? ["doorway"] : []),
  ];
}
