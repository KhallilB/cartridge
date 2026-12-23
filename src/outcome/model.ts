import { formatFieldValue } from "../approvals/model";
import {
  type FieldValue,
  type RecordDetail,
  isCount,
  isObj,
  parseRecordDetail,
  parseWireField,
  withListedName,
} from "../inspector/model";
import type { FieldDescriptor, ParseResult } from "../ipc/types";

export interface NameEntry {
  readonly value: number;
  readonly name: string;
}

export interface FieldLimit {
  readonly min: number | null;
  readonly max: number | null;
  readonly reason: string | null;
}

export interface OutcomePart {
  readonly text: string;
  readonly field: string | null;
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
}

export interface Outcome {
  readonly main: OutcomePiece;
  readonly members: readonly OutcomePiece[];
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
  after === null || error !== null || Object.hasOwn(after.record.fields, field);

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
  value?.kind === "u8" || value?.kind === "u16" || value?.kind === "u32" ? value.value : null;

/** The value in words: its name if it has one, and never a guess when its list lacks it. */
export function shownValue(value: FieldValue | undefined, names?: readonly NameEntry[]): string {
  const n = numberIn(value);
  if (n === null || !names) return formatFieldValue(value);
  return names.find((entry) => entry.value === n)?.name ?? `${n}, Unknown`;
}

/** What to call a member the game gives no name. */
export const memberName = (group: string | null | undefined, member: number): string =>
  `${group ?? "Member"} ${member + 1}`;

/** The same outcome with a name in place of every blank title. */
export function withTitles(
  { main, members }: Outcome,
  record: string,
  memberAt: (member: number) => string,
): Outcome {
  const named = (piece: OutcomePiece, name: string): OutcomePiece =>
    piece.title.text.trim() ? piece : { ...piece, title: { ...piece.title, text: name } };
  return { main: named(main, record), members: members.map((m, i) => named(m, memberAt(i))) };
}

/** A field's label where its group isn't shown, so a member's says which member it is. */
export const labelWithoutGroup = ({ label, display }: FieldDescriptor): string =>
  typeof display?.member === "number" ? label : (display?.short_label ?? label);

const isField = (v: unknown): v is string | null => v === null || typeof v === "string";

function each<T>(raw: unknown, parse: (item: unknown) => T | null): readonly T[] | null {
  if (!Array.isArray(raw)) return null;
  const items: T[] = [];
  for (const item of raw) {
    const parsed = parse(item);
    if (parsed === null) return null;
    items.push(parsed);
  }
  return items;
}

const readName = (raw: unknown): NameEntry | null =>
  isObj(raw) && isCount(raw.value) && typeof raw.name === "string"
    ? { value: raw.value, name: raw.name }
    : null;

const readPart = (raw: unknown): OutcomePart | null =>
  isObj(raw) && typeof raw.text === "string" && isField(raw.field)
    ? { text: raw.text, field: raw.field }
    : null;

function readPicture(raw: unknown): OutcomePicture | null {
  if (!isObj(raw) || typeof raw.set !== "string" || !isCount(raw.id)) return null;
  if (typeof raw.label !== "string" || !isField(raw.field)) return null;
  return { set: raw.set, id: raw.id, label: raw.label, field: raw.field };
}

function readPiece(raw: unknown): OutcomePiece | null {
  if (!isObj(raw)) return null;
  const picture = raw.picture === null ? null : readPicture(raw.picture);
  const title = readPart(raw.title);
  const details = each(raw.details, readPart);
  if (!title || !details || (raw.picture !== null && !picture)) return null;
  return { picture, title, details };
}

function readOutcome(raw: unknown): Outcome | null {
  if (!isObj(raw)) return null;
  const main = readPiece(raw.main);
  const members = each(raw.members, readPiece);
  return main && members ? { main, members } : null;
}

export function parseRecordView(raw: unknown): ParseResult<RecordView> {
  const detail = parseRecordDetail(raw);
  if (!detail.ok) return detail;
  const rawOutcome = isObj(raw) ? (raw.outcome ?? null) : null;
  const outcome = readOutcome(rawOutcome);
  if (rawOutcome !== null && !outcome) return { ok: false, error: "invalid outcome" };
  return { ok: true, value: { ...detail.value, outcome } };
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
    return { ok: false, error: "The reply couldn't be read" };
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
  return { ok: true, value: { project_id: raw.project_id, rev: raw.rev, list: raw.list, names } };
}
