import { formatFieldValue } from "../approvals/model";
import {
  type DerivedListItem,
  type DerivedValue,
  type EnableStorageAction,
  type FieldAvailability,
  type FieldValue,
  type RecordDetail,
  type ValueOrigin,
  isCount,
  isNumberKind,
  isObj,
  parseRecordDetail,
  parseWireField,
  withListedName,
} from "../inspector/model";
import { parseMemberCapabilities } from "../ipc/contracts";
import type {
  FieldDescriptor,
  FieldLimit,
  MemberCapabilities,
  ParseResult,
  RecordRef,
} from "../ipc/types";

export type {
  DerivedListItem,
  DerivedValue,
  EnableStorageAction,
  FieldAvailability,
  FieldLimit,
  RecordRef,
  ValueOrigin,
};

export interface NameEntry {
  readonly value: number;
  readonly name: string;
  readonly detail?: string | null;
}

/** What a record calls one it links to. */
export interface LinkName {
  readonly value: string;
  readonly name: string;
}

export type Named = NameEntry | LinkName;
export const isNumbered = (entry: Named): entry is NameEntry => typeof entry.value === "number";

export interface OutcomePart {
  readonly text: string;
  readonly field: string | null;
  /** What the text is about, as "Pace" is for "35". */
  readonly label?: string | null;
}

export interface OutcomePicture {
  readonly set: string;
  readonly id: number;
  readonly label: string;
  readonly field: string | null;
}

export interface OutcomePiece {
  readonly picture: OutcomePicture | null;
  readonly title: OutcomePart;
  readonly details: readonly OutcomePart[];
  readonly summary?: string | null;
}

const DIRECTIONS = ["up", "down", "left", "right"] as const;
export type Direction = (typeof DIRECTIONS)[number];

export interface Reach {
  readonly squares: number;
  readonly directions: readonly Direction[];
}

/** Where a record stands on a map, and which of its values say so. */
export interface OutcomePlace {
  readonly map: RecordRef;
  readonly map_name: string;
  readonly x: number;
  readonly y: number;
  readonly x_field: string;
  readonly y_field: string;
  readonly reach: Reach | null;
  readonly reach_field: string | null;
}

/** Other records that change along with this one. The list may include this one. */
export interface Shared {
  readonly text: string;
  readonly records: readonly RecordRef[];
}

export interface Outcome {
  readonly main: OutcomePiece;
  readonly members: readonly OutcomePiece[];
  readonly place?: OutcomePlace;
  readonly linked?: RecordRef;
  /** Why a link that should exist can't be shown. */
  readonly link_problem?: string;
}

export interface FieldOffer {
  readonly label: string;
  readonly value: FieldValue;
}

export interface OutcomeNote {
  readonly field: string;
  readonly text: string;
  readonly offer: FieldOffer | null;
}

export interface RecordView extends RecordDetail {
  readonly outcome: Outcome | null;
  readonly shared?: Shared;
  readonly member_capabilities?: MemberCapabilities;
}

export interface PreviewRecord {
  readonly schema_id: string;
  readonly entity_id: string;
  readonly before: RecordView;
  readonly after: RecordView | null;
  readonly notes: readonly OutcomeNote[];
  readonly error: string | null;
  /** The edits this answers, without those to a removed member. */
  readonly edits: Readonly<Record<string, FieldValue>>;
}

/** Whether a value still exists after the change. Only a good After can say that it doesn't. */
export const isStillThere = ({ after, error }: PreviewRecord, field: string): boolean =>
  after === null ||
  error !== null ||
  Object.hasOwn(after.record.fields, field) ||
  (after.availability !== undefined && Object.hasOwn(after.availability, field));

/** True when this record allows only the value it has, so there is nothing to choose. */
export const isOnlyChoice = (
  limit: FieldLimit | undefined,
  base: FieldValue | undefined,
  value: FieldValue | undefined,
): boolean =>
  limit !== undefined &&
  limit.min === limit.max &&
  limit.min === value?.value &&
  base?.value === value?.value;

/** The number behind a value that can have a name. */
export const numberIn = (value: FieldValue | undefined): number | null =>
  value && isNumberKind(value.kind) && typeof value.value === "number" ? value.value : null;

/** The value in words: its name if it has one, and never a guess when its list lacks it. */
export function shownValue(
  value: FieldValue | undefined,
  names?: readonly Named[],
  field?: FieldDescriptor,
): string {
  if (value?.kind === "list") {
    return value.value.length === 0
      ? "None"
      : value.value.map((item) => shownValue(item, names)).join(", ");
  }
  if (value?.kind === "bitset" && field?.field_type.kind === "bitset") {
    const picked = field.field_type.bits
      .filter((b) => ((value.value >>> b.bit) & 1) === 1)
      .map((b) => b.label);
    return picked.length > 0 ? picked.join(", ") : "None";
  }
  const n = numberIn(value);
  if (value?.kind === "entity_ref") {
    const link = names?.find((entry) => entry.value === value.value);
    return link?.name.trim() || formatFieldValue(value);
  }
  if (n === null || !names) return formatFieldValue(value);
  return names.find((entry) => entry.value === n)?.name ?? `${n}, Unknown`;
}

/** What these records call the ones they link to in this field. */
const linkNames = (name: string, records: readonly RecordDetail[]): readonly LinkName[] =>
  records.flatMap(({ record, names }) => {
    const [value, called] = [record.fields[name], names[name]];
    return value?.kind === "entity_ref" && called ? [{ value: value.value, name: called }] : [];
  });

/** A value's list of names, with what these records call the ones they hold. The last one wins. */
export function namesFor(
  { name, display, field_type: type }: FieldDescriptor,
  lists: ReadonlyMap<string, readonly NameEntry[]> | null,
  records: readonly RecordDetail[],
): readonly Named[] | undefined {
  if (type.kind === "entity_ref") return linkNames(name, records);
  const list = lists?.get(display?.names ?? "");
  if (!list) return undefined;
  const own = records.flatMap(({ record, names }) => {
    const fieldVal = record.fields[name];
    const called = names[name];
    if (called === undefined) return [];
    const value = numberIn(fieldVal);
    if (value !== null) return [{ value, name: called }];
    if (fieldVal?.kind === "list") {
      const parts = called.split(", ");
      if (parts.length === fieldVal.value.length) {
        return fieldVal.value.flatMap((item, i) => {
          const itemNum = numberIn(item);
          const itemName = parts[i];
          return itemNum === null || itemName === undefined
            ? []
            : [{ value: itemNum, name: itemName }];
        });
      }
    }
    return [];
  });
  const isListed = (entry: NameEntry) =>
    list.some(({ value, name }) => value === entry.value && name === entry.name);
  if (own.every(isListed)) return list;
  const all = new Map<number, NameEntry>(list.map((entry) => [entry.value, entry]));
  for (const entry of own) {
    const existing = all.get(entry.value);
    all.set(
      entry.value,
      existing?.detail !== undefined ? { ...existing, name: entry.name } : entry,
    );
  }
  return [...all.values()];
}

export const partInWords = ({ label, text }: Pick<OutcomePart, "label" | "text">): string =>
  label ? `${label} ${text}` : text;

/** What to call a member the game gives no name. */
export const memberName = (group: string | null | undefined, member: number): string =>
  `${group ?? "Member"} ${member + 1}`;

/** The same outcome with a name in place of every blank title. */
export function withTitles(
  outcome: Outcome,
  record: string,
  memberAt: (member: number) => string,
): Outcome {
  const { main, members } = outcome;
  const named = (piece: OutcomePiece, name: string): OutcomePiece =>
    piece.title.text.trim() ? piece : { ...piece, title: { ...piece.title, text: name } };
  return {
    ...outcome,
    main: named(main, record),
    members: members.map((m, i) => named(m, memberAt(i))),
  };
}

export const isTextOrNull = (v: unknown): v is string | null => v === null || typeof v === "string";

export function each<T>(raw: unknown, parse: (item: unknown) => T | null): readonly T[] | null {
  if (!Array.isArray(raw)) return null;
  const items: T[] = [];
  for (const item of raw) {
    const parsed = parse(item);
    if (parsed === null) return null;
    items.push(parsed);
  }
  return items;
}

const readName = (raw: unknown): NameEntry | null => {
  if (!isObj(raw) || !isCount(raw.value) || typeof raw.name !== "string") return null;
  if (raw.detail !== undefined && !isTextOrNull(raw.detail)) return null;
  return {
    value: raw.value,
    name: raw.name,
    ...(raw.detail !== undefined ? { detail: raw.detail } : {}),
  };
};

function readPart(raw: unknown): OutcomePart | null {
  if (!isObj(raw) || typeof raw.text !== "string" || !isTextOrNull(raw.field)) return null;
  const { text, field, label = null } = raw;
  return isTextOrNull(label) ? { text, field, label } : null;
}

export function readPicture(raw: unknown): OutcomePicture | null {
  if (!isObj(raw) || typeof raw.set !== "string" || !isCount(raw.id)) return null;
  if (typeof raw.label !== "string" || !isTextOrNull(raw.field)) return null;
  return { set: raw.set, id: raw.id, label: raw.label, field: raw.field };
}

function readPiece(raw: unknown): OutcomePiece | null {
  if (!isObj(raw)) return null;
  const picture = raw.picture === null ? null : readPicture(raw.picture);
  const title = readPart(raw.title);
  const details = each(raw.details, readPart);
  if (!title || !details || (raw.picture !== null && !picture)) return null;
  if (raw.summary !== undefined && !isTextOrNull(raw.summary)) return null;
  return {
    picture,
    title,
    details,
    ...(raw.summary !== undefined ? { summary: raw.summary } : {}),
  };
}

export const readRef = (raw: unknown): RecordRef | null =>
  isObj(raw) && typeof raw.schema_id === "string" && typeof raw.id === "string"
    ? { schema_id: raw.schema_id, id: raw.id }
    : null;

const readDirection = (raw: unknown): Direction | null =>
  DIRECTIONS.find((direction) => direction === raw) ?? null;

export function readReach(raw: unknown): Reach | null {
  if (!isObj(raw) || !isCount(raw.squares)) return null;
  const directions = each(raw.directions, readDirection);
  return directions ? { squares: raw.squares, directions } : null;
}

function readPlace(raw: unknown): OutcomePlace | null {
  if (!isObj(raw)) return null;
  const { map_name, x, y, x_field, y_field, reach_field = null } = raw;
  const map = readRef(raw.map);
  const reach = readReach(raw.reach);
  if (!map || typeof map_name !== "string" || !isCount(x) || !isCount(y)) return null;
  if (typeof x_field !== "string" || typeof y_field !== "string") return null;
  if ((!reach && (raw.reach ?? null) !== null) || !isTextOrNull(reach_field)) return null;
  return { map, map_name, x, y, x_field, y_field, reach, reach_field };
}

const readShared = (raw: unknown): Shared | null => {
  if (!isObj(raw) || typeof raw.text !== "string") return null;
  const records = each(raw.records, readRef);
  return records ? { text: raw.text, records } : null;
};

const readText = (raw: unknown): string | null => (typeof raw === "string" ? raw : null);

/** Undefined when it is missing or null, and null when it can't be read. */
export const optional = <T>(
  raw: unknown,
  read: (value: unknown) => T | null,
): T | null | undefined => ((raw ?? null) === null ? undefined : read(raw));

function readOutcome(raw: unknown): Outcome | null {
  if (!isObj(raw)) return null;
  const main = readPiece(raw.main);
  const members = each(raw.members, readPiece);
  const place = optional(raw.place, readPlace);
  const linked = optional(raw.linked, readRef);
  const link_problem = optional(raw.link_problem, readText);
  if (!main || !members || place === null || linked === null || link_problem === null) return null;
  return {
    main,
    members,
    ...(place && { place }),
    ...(linked && { linked }),
    ...(link_problem !== undefined && { link_problem }),
  };
}

export function parseRecordView(raw: unknown): ParseResult<RecordView> {
  const detail = parseRecordDetail(raw);
  if (!detail.ok) return detail;
  const rawOutcome = isObj(raw) ? (raw.outcome ?? null) : null;
  const outcome = readOutcome(rawOutcome);
  if (rawOutcome !== null && !outcome) return { ok: false, error: "invalid outcome" };
  const shared = optional(isObj(raw) ? raw.shared : null, readShared);
  if (shared === null) return { ok: false, error: "invalid shared list" };
  let member_capabilities: MemberCapabilities | undefined;
  if (isObj(raw) && raw.member_capabilities !== undefined && raw.member_capabilities !== null) {
    const caps = parseMemberCapabilities(raw.member_capabilities);
    if (!caps.ok) return caps;
    member_capabilities = caps.value;
  }
  return {
    ok: true,
    value: {
      ...detail.value,
      outcome,
      ...(shared && { shared }),
      ...(member_capabilities !== undefined && { member_capabilities }),
    },
  };
}

function readNote(raw: unknown): OutcomeNote | null {
  if (!isObj(raw) || typeof raw.field !== "string" || typeof raw.text !== "string") return null;
  const { field, text, offer = null } = raw;
  if (offer === null) return { field, text, offer };
  const value = isObj(offer) ? parseWireField(offer.value) : null;
  if (!isObj(offer) || typeof offer.label !== "string" || !value?.ok) return null;
  return { field, text, offer: { label: offer.label, value: value.value } };
}

type PreviewReply = Omit<PreviewRecord, "edits">;

function readPreviewRecord(raw: unknown): PreviewReply | null {
  if (!isObj(raw) || typeof raw.schema_id !== "string" || typeof raw.entity_id !== "string")
    return null;
  const { schema_id, entity_id, error = null } = raw;
  const before = parseRecordView(raw.before);
  const after = raw.after === null ? null : parseRecordView(raw.after);
  const notes = each(raw.notes, readNote);
  if (!before.ok || after?.ok === false || !notes) return null;
  // Exactly one of the two: a record without an After must say why.
  if (!(after ? error === null : typeof error === "string")) return null;
  return {
    schema_id,
    entity_id,
    before: { ...before.value, record: withListedName(before.value.record, raw.label) },
    after: after?.value ?? null,
    notes,
    error: typeof error === "string" ? error : null,
  };
}

export function parseChangePreview(raw: unknown): ParseResult<{
  readonly project_id: string;
  readonly rev: number;
  readonly records: readonly PreviewReply[];
}> {
  const records = isObj(raw) ? each(raw.records, readPreviewRecord) : null;
  if (!isObj(raw) || !records || typeof raw.project_id !== "string" || !isCount(raw.rev))
    return { ok: false, error: "The answer couldn't be read" };
  return { ok: true, value: { project_id: raw.project_id, rev: raw.rev, records } };
}

/** An empty list is refused: it could name nothing, and would hide the number field. */
export function parseNameList(raw: unknown): ParseResult<{
  readonly project_id: string;
  readonly rev: number;
  readonly list: string;
  readonly names: readonly NameEntry[];
}> {
  const names = isObj(raw) ? each(raw.names, readName) : null;
  if (
    !isObj(raw) ||
    !names?.length ||
    typeof raw.project_id !== "string" ||
    !isCount(raw.rev) ||
    typeof raw.list !== "string"
  )
    return { ok: false, error: "The names couldn't be read" };
  const { project_id, rev, list } = raw;
  return { ok: true, value: { project_id, rev, list, names } };
}
