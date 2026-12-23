import { formatOffset } from "../hex/hexModel";

/** Something the user pointed at with @, sent along with their message. */
export type Attachment =
  | {
      readonly kind: "entity";
      readonly schemaId: string;
      readonly schemaLabel: string;
      readonly entityId: string;
      readonly label: string;
    }
  | { readonly kind: "bytes"; readonly start: number; readonly end: number };

const HEADER = "\n\nAttached records and bytes:\n";
const MAX_QUERY = 40;
const oneLine = (text: string) => text.replace(/\s+/g, " ").trim();

export const attachmentLabel = (attachment: Attachment): string =>
  attachment.kind === "entity"
    ? oneLine(`${attachment.schemaLabel}: ${attachment.label}`)
    : attachment.start === attachment.end
      ? `Bytes ${formatOffset(attachment.start)}`
      : `Bytes ${formatOffset(attachment.start)}-${formatOffset(attachment.end)}`;

export const attachmentKey = (attachment: Attachment): string =>
  attachment.kind === "entity"
    ? `${attachment.schemaId}#${attachment.entityId}`
    : `${attachment.start}-${attachment.end}`;

/** The agent command takes only a prompt, so attachments travel as a plain block at its end. */
export function withContext(prompt: string, attachments: readonly Attachment[]): string {
  if (attachments.length === 0) return prompt;
  const lines = attachments.map((attachment) =>
    attachment.kind === "entity"
      ? `- ${attachmentLabel(attachment)} [schema_id=${attachment.schemaId} entity_id=${attachment.entityId}]`
      : `- ${attachmentLabel(attachment)}`,
  );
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
    attachments: lines.map((line) => line.slice(2).replace(/ \[schema_id=.*\]$/, "")),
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
