import {
  type EntityRecord,
  type FieldValue,
  formatBytes,
  formatPointer,
  parseWireField,
} from "../inspector/model";
import type { EntitySchema, ParseResult, ProposalSummary } from "../ipc/types";
import type { Square } from "../map/look";
import { formatVersionLabel, versionInWords } from "../ui/versionLabel";
import { canBeSeen } from "./words";

export interface AgentFocus {
  readonly schemaId: string;
  readonly entityId: string;
  readonly summary: string;
  /** The square of a map it means, if it named one. */
  readonly square: Square | null;
  readonly seq: number;
  readonly timestampMs: number;
}

export interface RecordEdit {
  readonly schemaId: string;
  readonly entityId: string;
  readonly fields: Readonly<Record<string, FieldValue>>;
}

export interface BytePatch {
  readonly offset: number;
  readonly bytes: readonly number[];
}

/** What the agent says one patch is. */
export interface PatchPart {
  readonly name: string;
  /** Its bytes are one whole number, lowest byte first. */
  readonly number: boolean;
  readonly canBeNegative: boolean;
}

/** The agent's own words, which nothing has checked. */
export interface Description {
  /** Null when nothing in it can be seen. */
  readonly whatChanges: string | null;
  /** One for each patch, in the same order. */
  readonly parts: readonly PatchPart[];
}

export type ParsedProposalPayload =
  | {
      readonly kind: "record_edits";
      readonly edits: readonly RecordEdit[];
      readonly patches: readonly BytePatch[];
    }
  | {
      readonly kind: "byte_patches";
      readonly patches: readonly BytePatch[];
      /** Null for suggestions made before agents had to say what changes. */
      readonly description: Description | null;
      /** It says what it changes, but part of that can't be read. */
      readonly damagedDetail: boolean;
    }
  /** Records made, changed or deleted by `authoring_reconcile`, which stores no fields. */
  | { readonly kind: "bundle"; readonly patches: readonly BytePatch[]; readonly words: string }
  | {
      readonly kind: "replace_rom";
      readonly blobSha256: string;
      readonly sourceRev: number;
      readonly changedBytes: number;
      readonly capabilitiesLost: readonly string[];
    }
  | { readonly kind: "revert_to_revision"; readonly targetRevision: number }
  | { readonly kind: "checkpoint_pin"; readonly rev: number; readonly label: string }
  | { readonly kind: "checkpoint_rewind"; readonly checkpointId: string };

export type ProposalRejectReason = "consumed" | "expired" | "stale" | "invalid";
export type ProposalEligibility =
  | { readonly eligible: true; readonly reason: null; readonly label: string }
  | { readonly eligible: false; readonly reason: ProposalRejectReason; readonly label: string };

export const count = (n: number, one: string) =>
  `${n.toLocaleString("en-US")} ${one}${n === 1 ? "" : "s"}`;

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isNonEmpty = (v: unknown): v is string => typeof v === "string" && v.trim().length > 0;
const isNonNegInt = (v: unknown): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
const isByte = (v: unknown): v is number => isNonNegInt(v) && v <= 0xff;

function parsePatches(raw: unknown): ParseResult<readonly BytePatch[]> {
  if (!Array.isArray(raw)) return { ok: false, error: "patches must be an array" };
  const patches: BytePatch[] = [];
  for (const item of raw) {
    if (
      !isObj(item) ||
      !isNonNegInt(item.offset) ||
      !Array.isArray(item.bytes) ||
      item.bytes.length === 0 ||
      !item.bytes.every(isByte) ||
      !Number.isSafeInteger(item.offset + item.bytes.length)
    )
      return { ok: false, error: "invalid BytePatch entry" };
    patches.push({ offset: item.offset, bytes: item.bytes });
  }
  return { ok: true, value: patches };
}

function parseRecordEdit(
  schemaId: unknown,
  entityId: unknown,
  changes: unknown,
): ParseResult<RecordEdit> {
  if (!isNonEmpty(schemaId) || !isNonEmpty(entityId) || !isObj(changes))
    return { ok: false, error: "invalid record edit" };
  const fields: Record<string, FieldValue> = {};
  for (const [name, value] of Object.entries(changes)) {
    const parsed = parseWireField(value);
    if (!parsed.ok) return parsed;
    fields[name] = parsed.value;
  }
  if (Object.keys(fields).length === 0) return { ok: false, error: "nothing is changed" };
  return { ok: true, value: { schemaId, entityId, fields } };
}

/** Null unless every edit can be read: part of the list would hide what else is saved. */
function parseRecordEdits(raw: unknown): readonly RecordEdit[] | null {
  if (!Array.isArray(raw) || raw.length === 0) return null;
  const edits: RecordEdit[] = [];
  for (const item of raw) {
    const edit = isObj(item) ? parseRecordEdit(item.schema_id, item.id, item.changes) : null;
    if (!edit?.ok) return null;
    edits.push(edit.value);
  }
  return edits;
}

const NUMBER_SIZES = [1, 2, 4];
const seen = (text: string): string | null => (canBeSeen(text) ? text : null);

/** Null when it has none, and undefined when what is there can't be read. */
function parseDescription(
  { what_changes, parts }: Record<string, unknown>,
  patches: readonly BytePatch[],
): Description | null | undefined {
  if (what_changes == null && parts == null) return null;
  if (typeof what_changes !== "string" || !Array.isArray(parts) || parts.length !== patches.length)
    return undefined;
  const read = patches.flatMap(({ bytes }, i): PatchPart[] => {
    const part: unknown = parts[i];
    if (!isObj(part)) return [];
    const { name, number, can_be_negative: canBeNegative } = part;
    if (typeof name !== "string") return [];
    if (typeof number !== "boolean" || typeof canBeNegative !== "boolean") return [];
    if (number && !NUMBER_SIZES.includes(bytes.length)) return [];
    return [{ name: seen(name) ?? "Unnamed part", number, canBeNegative }];
  });
  return read.length === patches.length
    ? { whatChanges: seen(what_changes), parts: read }
    : undefined;
}

/** As `authoring.rs` sums one up, with the `ref` of each part. A version's name can be cut short. */
const BUNDLE = /^Authoring bundle \((\d+) resource\(s\): (?:(.+)\)|(.+…))$/s;

/** What a bundle's own summary says it changes, or null when `summary` isn't one. */
export function bundleWords(summary: unknown): string | null {
  const [, parts, whole, cut] = (typeof summary === "string" && BUNDLE.exec(summary)) || [];
  const refs = whole ?? cut ?? "";
  if (parts === undefined) return null;
  if (!canBeSeen(refs)) return "Linked changes";
  return parts === "1" ? refs : `${parts} linked changes: ${refs}`;
}

export function parseProposalPayload(patchJson: string): ParseResult<ParsedProposalPayload> {
  let raw: unknown;
  try {
    raw = JSON.parse(patchJson);
  } catch {
    return { ok: false, error: "invalid JSON" };
  }
  if (!isObj(raw) || typeof raw.kind !== "string")
    return { ok: false, error: "missing proposal kind" };
  if (raw.kind === "byte_patches") {
    const parsed = parsePatches(raw.patches);
    if (!parsed.ok) return parsed;
    const patches = parsed.value;
    const { parts, fields, edits: listed } = raw;
    const words =
      [parts, fields, listed].every((it) => it == null) && bundleWords(raw.what_changes);
    if (words && patches.length > 0) return { ok: true, value: { kind: "bundle", patches, words } };
    // Stored as one or the other. If both are there, damage to either could hide a change.
    const one =
      raw.fields != null ? parseRecordEdit(raw.schema_id, raw.entity_id, raw.fields) : undefined;
    const several = raw.edits != null ? parseRecordEdits(raw.edits) : undefined;
    const description = parseDescription(raw, patches);
    const damagedDetail = one?.ok === false || several === null || description === undefined;
    const edits = one?.ok ? [one.value] : several;
    if (edits && !damagedDetail)
      return { ok: true, value: { kind: "record_edits", edits, patches } };
    if (patches.length === 0) return { ok: false, error: "there is nothing to change" };
    return {
      ok: true,
      value: { kind: "byte_patches", patches, description: description ?? null, damagedDetail },
    };
  }
  if (raw.kind === "replace_rom") {
    if (!isNonEmpty(raw.blob_sha256) || !isNonNegInt(raw.source_rev))
      return { ok: false, error: "invalid replace_rom payload" };
    // Unknown impact is not "nothing lost": without both, the import cannot be approved.
    const lost = raw.capabilities_lost;
    if (
      !isNonNegInt(raw.changed_bytes) ||
      !Array.isArray(lost) ||
      !lost.every((c) => typeof c === "string")
    )
      return { ok: false, error: "replace_rom payload does not say what it changes" };
    return {
      ok: true,
      value: {
        kind: "replace_rom",
        blobSha256: raw.blob_sha256,
        sourceRev: raw.source_rev,
        changedBytes: raw.changed_bytes,
        capabilitiesLost: lost,
      },
    };
  }
  if (raw.kind === "revert_to_revision") {
    return isNonNegInt(raw.target_revision)
      ? { ok: true, value: { kind: "revert_to_revision", targetRevision: raw.target_revision } }
      : { ok: false, error: "invalid target_revision" };
  }
  if (raw.kind === "checkpoint_pin") {
    return isNonNegInt(raw.rev) && isNonEmpty(raw.label)
      ? { ok: true, value: { kind: "checkpoint_pin", rev: raw.rev, label: raw.label } }
      : { ok: false, error: "invalid checkpoint_pin payload" };
  }
  if (raw.kind === "checkpoint_rewind") {
    return isNonEmpty(raw.checkpoint_id)
      ? { ok: true, value: { kind: "checkpoint_rewind", checkpointId: raw.checkpoint_id } }
      : { ok: false, error: "invalid checkpoint_rewind payload" };
  }
  return { ok: false, error: `unknown proposal kind: ${raw.kind}` };
}

const NO_EDITS: readonly RecordEdit[] = [];

/** The record edits a suggestion describes; none when it can only be shown as bytes. */
export const recordEditsIn = (parsed: ParseResult<ParsedProposalPayload>): readonly RecordEdit[] =>
  parsed.ok && parsed.value.kind === "record_edits" ? parsed.value.edits : NO_EDITS;

/** What an agent says a suggestion changes, or null when it doesn't. */
export function whatChangesIn(parsed: ParseResult<ParsedProposalPayload>): string | null {
  if (!parsed.ok) return null;
  if (parsed.value.kind === "bundle") return parsed.value.words;
  return parsed.value.kind === "byte_patches"
    ? (parsed.value.description?.whatChanges ?? null)
    : null;
}

/** The patches to show as bytes, or null when this game's records say what changes. */
export function patchesToShow(
  parsed: ParseResult<ParsedProposalPayload>,
  schemas: readonly EntitySchema[] = [],
): readonly BytePatch[] | null {
  if (!parsed.ok) return null;
  if (parsed.value.kind === "byte_patches") return parsed.value.patches;
  if (parsed.value.kind !== "record_edits") return null;
  const isListed = ({ schemaId }: RecordEdit) => schemas.some(({ id }) => id === schemaId);
  return parsed.value.edits.every(isListed) ? null : parsed.value.patches;
}

export const isEditTo = (edit: RecordEdit, record?: EntityRecord): boolean =>
  edit.schemaId === record?.schema_id && edit.entityId === record.id;

/** Where a proposal's first byte lands, or null when it is not a byte-level change. */
export function firstPatchOffset(patchJson: string): number | null {
  try {
    const raw: unknown = JSON.parse(patchJson);
    const first = isObj(raw) && Array.isArray(raw.patches) ? raw.patches[0] : null;
    return isObj(first) && isNonNegInt(first.offset) ? first.offset : null;
  } catch {
    return null;
  }
}

/** The player's own edits and undos are staged too. `dispatch` in `registry.rs` keeps agents off these ids. */
export const stagedByPlayer = (p: ProposalSummary) =>
  /^(edit|undo)-\d+-\d+(?::kept:.+)?$/.test(p.request_id);

export function evaluateProposal(
  proposal: ProposalSummary,
  headRev: number,
  nowMs: number = Date.now(),
): ProposalEligibility {
  const again = stagedByPlayer(proposal) ? "Make it again" : "Ask the agent for a new one";
  if (proposal.status !== "pending")
    return {
      eligible: false,
      reason: "consumed",
      label: `Already ${proposal.status === "committed" ? "approved" : proposal.status}`,
    };
  if (proposal.expires_at > 0 && Math.floor(nowMs / 1000) >= proposal.expires_at)
    return {
      eligible: false,
      reason: "expired",
      label: `It has expired. ${again}`,
    };
  if (proposal.expected_revision !== headRev) {
    return {
      eligible: false,
      reason: "stale",
      label: `It was made for ${versionInWords(proposal.expected_revision)}, but the game is now ${formatVersionLabel(headRev)}. ${again}`,
    };
  }
  const parsed = parseProposalPayload(proposal.patch_json);
  if (!parsed.ok)
    return { eligible: false, reason: "invalid", label: "This suggestion can't be read" };
  if (parsed.value.kind === "byte_patches" && parsed.value.damagedDetail)
    return { eligible: false, reason: "invalid", label: "Part of this suggestion can't be read" };
  return { eligible: true, reason: null, label: "Waiting for you" };
}

/** As the runtime's `store.rs` writes it, before the newer suggestion's id. */
const REPLACED_BY = "replaced_by:";

/** The newer suggestion that took this one's place. */
export function replacedBy({ id, status, reject_reason }: ProposalSummary): string | null {
  if (status !== "rejected" || !reject_reason?.startsWith(REPLACED_BY)) return null;
  const newer = reject_reason.slice(REPLACED_BY.length);
  return newer && newer !== id ? newer : null;
}

/** A reason can be a person's own words, so the newer suggestion must be a known one. */
export function wasReplaced(
  proposal: ProposalSummary,
  known: readonly ProposalSummary[] = [],
): boolean {
  const newer = replacedBy(proposal);
  return known.some(({ id }) => id === newer);
}

/** The last of those that took a suggestion's place one after another, or itself when none did. */
export function newestOf(id: string, proposals: readonly ProposalSummary[]): string {
  const known = new Map(proposals.map((proposal) => [proposal.id, proposal]));
  const passed = new Set([id]);
  for (let at = known.get(id); at; ) {
    const newer = known.get(replacedBy(at) ?? "");
    if (!newer || passed.has(newer.id)) return at.id;
    passed.add(newer.id);
    at = newer;
  }
  return id;
}

/** A replaced suggestion that waits again, as the person holds on to it. `newer` waits as well. */
export const holdOn = (proposal: ProposalSummary, newer: string | null): ProposalSummary => ({
  ...proposal,
  status: "pending",
  reject_reason: `${REPLACED_BY}${newer ?? ""}`,
});

/** Null unless the person holds on to it. Empty when nothing newer waits. */
export const heldOver = ({ status, reject_reason }: ProposalSummary): string | null =>
  status === "pending" && reject_reason?.startsWith(REPLACED_BY)
    ? reject_reason.slice(REPLACED_BY.length)
    : null;

/** Stored with the newer suggestion, before the older one's id. Agents read it too. */
export const OLDER_APPROVED = "The older suggestion was approved with edits instead: ";

/** Suffix on a player-staged request_id when saving a held older suggestion. */
export const KEPT_OLDER = ":kept:";

/** Whether this was approved, and not the newer one that had taken its place. */
export const wasHeld = ({ id }: ProposalSummary, known: readonly ProposalSummary[] = []) =>
  known.some(
    ({ status, request_id, reject_reason }) =>
      reject_reason === `${OLDER_APPROVED}${id}` ||
      (status === "committed" &&
        /^edit-\d+-\d+:kept:/.test(request_id) &&
        request_id.slice(request_id.indexOf(KEPT_OLDER) + KEPT_OLDER.length) === id),
  );

/** How many suggestions a person can still approve. */
export const countWaiting = (proposals: readonly ProposalSummary[], headRev: number): number =>
  proposals.filter((p) => evaluateProposal(p, headRev).eligible).length;

export function parseAgentFocusPayload(
  raw: unknown,
  seq: number,
  timestampMs: number,
): ParseResult<AgentFocus> {
  if (!isObj(raw) || !isNonEmpty(raw.entity_type) || !isNonEmpty(raw.entity_id))
    return { ok: false, error: "invalid agent.focus payload" };
  const { x, y } = raw;
  return {
    ok: true,
    value: {
      schemaId: raw.entity_type,
      entityId: raw.entity_id,
      summary: typeof raw.summary === "string" ? raw.summary : "",
      square: isNonNegInt(x) && isNonNegInt(y) ? { x, y } : null,
      seq,
      timestampMs,
    },
  };
}

/** Instead of a link's id, which can be a place in the file. */
export const UNNAMED = "Record with no known name";

export function formatFieldValue(v?: FieldValue): string {
  if (!v) return "—";
  if (v.kind === "entity_ref") return v.value.trim() ? UNNAMED : "Nothing";
  if (v.kind === "pointer") return formatPointer(v.value);
  if (v.kind === "bytes") return formatBytes(v.value);
  if (v.kind === "bool") return v.value ? "On" : "Off";
  if (v.kind === "scaled_int") {
    if (v.value.display != null) return String(v.value.display);
    if (v.value.raw != null) return `${v.value.raw} (raw)`;
    return "—";
  }
  if (v.kind === "bitset") return `0x${(v.value >>> 0).toString(16).toUpperCase()}`;
  if (v.kind === "list") {
    return v.value.length === 0 ? "None" : v.value.map((item) => formatFieldValue(item)).join(", ");
  }
  return String(v.value);
}

export const buildRevertProposePayload = (
  projectId: string,
  requestId: string,
  targetRevision: number,
  expectedRevision: number,
): Record<string, unknown> => ({
  id: `prop-revert-${requestId}`,
  project_id: projectId,
  request_id: requestId,
  target_revision: targetRevision,
  expected_revision: expectedRevision,
});
