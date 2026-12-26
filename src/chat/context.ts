import { formatOffset } from "../hex/hexModel";
import type { Square } from "../map/look";
import { inWords } from "../map/place";

interface OnMap {
  readonly mapId: string;
  readonly mapName: string;
}

/** Something the user pointed at with @ or picked on a map, sent along with their message. */
export type Attachment =
  | {
      readonly kind: "entity";
      readonly schemaId: string;
      readonly schemaLabel: string;
      readonly entityId: string;
      readonly label: string;
      /** Where they stand, when picked on a map. */
      readonly at?: Square & Pick<OnMap, "mapName">;
    }
  | ({ readonly kind: "map" } & OnMap)
  | ({ readonly kind: "place" } & OnMap & Square)
  | { readonly kind: "bytes"; readonly start: number; readonly end: number };

const HEADER = "\n\nAttached records and bytes:\n";
const MAX_QUERY = 40;
const MAX_NAME = 80;
/** Brackets hold the ids. The rest can't be seen, turns text around, or hides words in a name. */
const NOT_IN_NAMES = /[[\]\ufff9-\ufffb]|(?![\u200c\u200d])\p{Default_Ignorable_Code_Point}/gu;
/** Some scripts and emoji need these two, but only between what can be seen. */
const EDGE_JOINERS = /(^|[\s\p{Cc}])[\u200c\u200d]|[\u200c\u200d](?=[\s\p{Cc}]|$)/gu;

/** A name from the game, kept from looking like an id or another line of the message. */
export function plainName(name: string): string {
  const letters = [
    ...name
      .replace(NOT_IN_NAMES, "")
      .replace(/([\u200c\u200d])[\u200c\u200d]+/g, "$1")
      .replace(EDGE_JOINERS, "$1")
      .replace(/[\s\p{Cc}]+/gu, " ")
      .trim(),
  ];
  if (letters.length > MAX_NAME) return `${letters.slice(0, MAX_NAME).join("")}…`;
  return letters.join("") || "No name";
}

export function attachmentLabel(attachment: Attachment): string {
  switch (attachment.kind) {
    case "entity": {
      const { schemaLabel, label, at } = attachment;
      const where = at ? `, ${inWords(at)} on ${plainName(at.mapName)}` : "";
      return `${plainName(schemaLabel)}: ${plainName(label)}${where}`;
    }
    case "map":
      return plainName(attachment.mapName);
    case "place":
      return `${inWords(attachment)} on ${plainName(attachment.mapName)}`;
    case "bytes": {
      const [start, end] = [formatOffset(attachment.start), formatOffset(attachment.end)];
      return start === end ? `Bytes ${start}` : `Bytes ${start}-${end}`;
    }
  }
}

/** The exact ids for the agent, which its tools take. Bytes are named by their label. */
function idsOf(attachment: Attachment): string {
  switch (attachment.kind) {
    case "entity":
      return `schema_id=${attachment.schemaId} entity_id=${attachment.entityId}`;
    case "map":
      return `map_id=${attachment.mapId}`;
    case "place":
      return `map_id=${attachment.mapId} x=${attachment.x} y=${attachment.y}`;
    case "bytes":
      return "";
  }
}

export const attachmentKey = (attachment: Attachment): string =>
  idsOf(attachment) || attachmentLabel(attachment);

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
    attachments: lines.map((line) => line.slice(2).replace(/ \[(?:schema_id|map_id)=.*\]$/, "")),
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
