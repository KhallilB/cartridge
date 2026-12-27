import { formatOffset } from "../hex/hexModel";
import type { FieldValue } from "../inspector/model";
import type { Square } from "../map/look";
import { inWords } from "../map/place";
import { pointMark } from "../map/points";

interface OnMap {
  readonly mapId: string;
  readonly mapName: string;
}

/** What the user changed in one record and didn't save yet. */
export interface Changes {
  readonly kind: "changes";
  /** The suggestion they changed it in. Null for their own unsaved changes. */
  readonly suggestionId: string | null;
  readonly schemaId: string;
  readonly entityId: string;
  readonly label: string;
  /** Where they stand, when someone else on the map has the same name. */
  readonly at?: Square;
  /** It is in a suggestion that isn't under review, which the words then say. */
  readonly isAside?: boolean;
  /** Each change as the editor says it, in the order of `fields`. */
  readonly words: readonly string[];
  /** Null is what the game has, while that isn't read. */
  readonly fields: readonly (readonly [name: string, value: FieldValue | null])[];
}

interface Numbered {
  /** Of a point on the map, which is also in the text. */
  readonly n?: number;
}

/** Something the user pointed at with @ or picked on a map, sent along with their message. */
export type Attachment =
  | (Numbered & {
      readonly kind: "entity";
      readonly schemaId: string;
      readonly schemaLabel: string;
      readonly entityId: string;
      readonly label: string;
      /** Where they stand, when picked on a map. */
      readonly at?: Square & Pick<OnMap, "mapName">;
      /** Someone else on the map has the same name. */
      readonly isShared?: boolean;
    })
  | ({ readonly kind: "map" } & OnMap)
  | ({ readonly kind: "place"; readonly to?: Square | null } & OnMap & Square & Numbered)
  | Changes
  | { readonly kind: "bytes"; readonly start: number; readonly end: number };

const HEADER = "\n\nAttached records and bytes:\n";
const MAX_QUERY = 40;
const MAX_NAME = 80;
/** Brackets hold the ids. The rest can't be seen, turns text around, or hides words in a name. */
const NOT_IN_NAMES =
  /[[\]\u2800\ufff9-\ufffb]|(?![\u200c\u200d])\p{Default_Ignorable_Code_Point}/gu;
/** Some scripts and emoji need these two, but only between what can be seen. */
const EDGE_JOINERS = /(^|[\s\p{Cc}])[\u200c\u200d]|[\u200c\u200d](?=[\s\p{Cc}]|$)/gu;

/** The same characters in exact text, which has to keep them. */
const UNSEEN = /[\p{Cc}\p{Zl}\p{Zp}\u2800\ufff9-\ufffb]|\p{Default_Ignorable_Code_Point}/gu;

/** Text from the game on one line, without what can't be seen or looks like an id. */
export const plainText = (text: string): string =>
  text
    .replace(NOT_IN_NAMES, "")
    // Only a point has one of these.
    .replace(/[①-⑨]/g, (mark) => `${mark.charCodeAt(0) - 0x245f}`)
    .replace(/([\u200c\u200d])[\u200c\u200d]+/g, "$1")
    .replace(EDGE_JOINERS, "$1")
    .replace(/[\s\p{Cc}]+/gu, " ")
    .trim();

/** A name from the game, kept from looking like an id or another line of the message. */
export function plainName(name: string): string {
  const letters = [...plainText(name)];
  if (letters.length > MAX_NAME) return `${letters.slice(0, MAX_NAME).join("")}…`;
  return letters.join("") || "No name";
}

/** A name with its square, as the list on the map tells apart those who share one. */
export const nameAt = (name: string, at: Square | undefined): string =>
  `${plainName(name)}${at ? ` (${at.x}, ${at.y})` : ""}`;

const numberOf = ({ n }: Numbered) => (n === undefined ? "" : `${pointMark(n)} `);

export function attachmentLabel(attachment: Attachment): string {
  switch (attachment.kind) {
    case "entity": {
      const { schemaLabel, label, at } = attachment;
      const where = at ? `, ${inWords(at)} on ${plainName(at.mapName)}` : "";
      return `${numberOf(attachment)}${plainName(schemaLabel)}: ${plainName(label)}${where}`;
    }
    case "map":
      return plainName(attachment.mapName);
    case "place": {
      const where = attachment.to
        ? `${inWords(attachment)} to ${inWords(attachment.to)}`
        : inWords(attachment);
      return `${numberOf(attachment)}${where} on ${plainName(attachment.mapName)}`;
    }
    case "changes":
      return `${nameAt(attachment.label, attachment.at)}, with your changes${attachment.isAside ? " to a suggestion" : ""}: ${attachment.words.join(", ")}`;
    case "bytes": {
      const [start, end] = [formatOffset(attachment.start), formatOffset(attachment.end)];
      return start === end ? `Bytes ${start}` : `Bytes ${start}-${end}`;
    }
  }
}

/** One line of JSON. What can't be seen is escaped, so the value stays exact. */
function exactValues(fields: Changes["fields"]): string {
  const values = Object.fromEntries(fields.map(([name, value]) => [name, value?.value ?? null]));
  const toAscii = (unseen: string) =>
    Array.from(
      { length: unseen.length },
      (_, i) => `\\u${unseen.charCodeAt(i).toString(16).padStart(4, "0")}`,
    ).join("");
  return JSON.stringify(values).replace(UNSEEN, toAscii);
}

/** The exact ids for the agent, which its tools take. Bytes are named by their label. */
function idsOf(attachment: Attachment): string {
  switch (attachment.kind) {
    case "entity":
      return `schema_id=${attachment.schemaId} entity_id=${attachment.entityId}`;
    case "map":
      return `map_id=${attachment.mapId}`;
    case "place": {
      const end = attachment.to ? ` to_x=${attachment.to.x} to_y=${attachment.to.y}` : "";
      return `map_id=${attachment.mapId} x=${attachment.x} y=${attachment.y}${end}`;
    }
    case "changes": {
      const { suggestionId, schemaId, entityId, fields } = attachment;
      const of = suggestionId === null ? "you" : `suggestion suggestion_id=${suggestionId}`;
      const values = exactValues(fields);
      return `changes_of=${of} schema_id=${schemaId} entity_id=${entityId} fields=${values}`;
    }
    case "bytes":
      return "";
  }
}

/** Someone picked who is also a point is two things: "him" and "①". */
export const attachmentKey = (attachment: Attachment): string =>
  ("n" in attachment ? numberOf(attachment) : "") +
  (idsOf(attachment) || attachmentLabel(attachment));

/** The agent command takes only a prompt, so attachments travel as a plain block at its end. */
export function withContext(prompt: string, attachments: readonly Attachment[]): string {
  if (attachments.length === 0) return prompt;
  const lines = attachments.map((attachment) => {
    const ids = idsOf(attachment);
    return `- ${attachmentLabel(attachment)}${ids && ` [${ids}]`}`;
  });
  return `${prompt}${HEADER}${lines.join("\n")}`;
}

/** Splits a sent prompt back into the user's words and the names of what they attached. */
export function splitPrompt(sent: string): {
  readonly text: string;
  readonly attachments: readonly string[];
} {
  const at = sent.lastIndexOf(HEADER);
  const lines = at < 0 ? [] : sent.slice(at + HEADER.length).split("\n");
  if (lines.length === 0 || !lines.every((line) => line.startsWith("- "))) {
    return { text: sent, attachments: [] };
  }
  return {
    text: sent.slice(0, at),
    attachments: lines.map((line) =>
      line.slice(2).replace(/ \[(?:schema_id|map_id|changes_of)=.*\]$/, ""),
    ),
  };
}

export interface Mention {
  /** Where the @ sits, so a pick can replace what was typed. */
  readonly start: number;
  readonly query: string;
}

export function activeMention(text: string, caret: number): Mention | null {
  const start = text.lastIndexOf("@", caret - 1);
  if (start < 0 || caret <= start) return null;
  // An @ inside a word is an address, not a mention.
  if (start > 0 && !/\s/.test(text[start - 1] ?? "")) return null;
  const query = text.slice(start + 1, caret);
  return query.length > MAX_QUERY || query.includes("\n") ? null : { start, query };
}

/** Reads `0x1F0`, `0x1F0-0x1FF` or `1f0-200`; a bare hex word is too easily a name. */
export function parseByteRange(text: string, romSize: number): Attachment | null {
  const match = /^(0x)?([0-9a-f]{1,8})(?:\s*-\s*(?:0x)?([0-9a-f]{1,8}))?$/i.exec(text.trim());
  if (!match?.[2] || (!match[1] && !match[3])) return null;
  const start = Number.parseInt(match[2], 16);
  const end = match[3] ? Number.parseInt(match[3], 16) : start;
  return start <= end && end < romSize ? { kind: "bytes", start, end } : null;
}
