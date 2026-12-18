import type { ParseResult } from "../ipc/contracts";

export const HEX_PAGE_BYTES = 1024;
export const HEX_ROW_BYTES = 16;

export interface RomRegion {
  readonly rev: number;
  readonly offset: number;
  readonly bytes: readonly number[];
}

export interface RomHunk {
  readonly offset: number;
  readonly before: readonly number[];
  readonly after: readonly number[];
}

export interface RomDiff {
  readonly hunks: readonly RomHunk[];
  readonly total: number;
  readonly nextOffset: number | null;
}

export interface HexRow {
  readonly offset: string;
  readonly hex: string;
  readonly text: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isCount = (v: unknown): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
const isBytes = (v: unknown): v is number[] =>
  Array.isArray(v) && v.every((b) => isCount(b) && b <= 0xff);

export const formatOffset = (offset: number) =>
  `0x${offset.toString(16).toUpperCase().padStart(8, "0")}`;

export const formatBytes = (bytes: readonly number[]) =>
  bytes.map((b) => b.toString(16).toUpperCase().padStart(2, "0")).join(" ");

export const rowStart = (offset: number) => offset - (offset % HEX_ROW_BYTES);

export function parseOffset(text: string): number | null {
  const digits = /^(?:0x)?([0-9a-f]{1,8})$/i.exec(text.trim())?.[1];
  return digits ? Number.parseInt(digits, 16) : null;
}

export function hexRows(offset: number, bytes: readonly number[]): readonly HexRow[] {
  const rows: HexRow[] = [];
  for (let at = 0; at < bytes.length; at += HEX_ROW_BYTES) {
    const row = bytes.slice(at, at + HEX_ROW_BYTES);
    const halves = [row.slice(0, 8), row.slice(8)].filter((half) => half.length > 0);
    rows.push({
      offset: formatOffset(offset + at),
      hex: halves.map(formatBytes).join("  "),
      text: row.map((b) => (b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : ".")).join(""),
    });
  }
  return rows;
}

export function parseRomRegion(raw: unknown): ParseResult<RomRegion> {
  if (
    !isRecord(raw) ||
    !isCount(raw.rev) ||
    !isCount(raw.offset) ||
    !isBytes(raw.bytes) ||
    raw.bytes.length !== raw.len
  ) {
    return { ok: false, error: "invalid RomRegion" };
  }
  return { ok: true, value: { rev: raw.rev, offset: raw.offset, bytes: raw.bytes } };
}

export function parseRomDiff(raw: unknown): ParseResult<RomDiff> {
  const invalid = { ok: false, error: "invalid RomDiff" } as const;
  if (!isRecord(raw) || !isCount(raw.total_hunks) || !Array.isArray(raw.hunks)) return invalid;
  const hunks: RomHunk[] = [];
  for (const hunk of raw.hunks) {
    if (!isRecord(hunk) || !isCount(hunk.offset)) return invalid;
    if (!isBytes(hunk.base_bytes) || !isBytes(hunk.new_bytes)) return invalid;
    hunks.push({ offset: hunk.offset, before: hunk.base_bytes, after: hunk.new_bytes });
  }
  const next = raw.next_offset;
  if (next !== null && !isCount(next)) return invalid;
  // A cursor at or behind the last hunk would page over the same changes forever.
  if (next !== null && next <= (hunks.at(-1)?.offset ?? -1)) return invalid;
  return { ok: true, value: { hunks, total: raw.total_hunks, nextOffset: next } };
}
