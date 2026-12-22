export type Inline =
  | { readonly kind: "text" | "code"; readonly text: string }
  | { readonly kind: "strong" | "em" | "strike"; readonly children: readonly Inline[] }
  | { readonly kind: "link"; readonly href: string; readonly children: readonly Inline[] };

type Align = "left" | "right" | "center" | null;

export type Block =
  | { readonly kind: "heading"; readonly level: number; readonly children: readonly Inline[] }
  | { readonly kind: "paragraph"; readonly children: readonly Inline[] }
  | { readonly kind: "code"; readonly language: string; readonly text: string }
  | { readonly kind: "quote"; readonly children: readonly Block[] }
  | { readonly kind: "rule" }
  | {
      readonly kind: "list";
      /** First number, or null for bullets. */
      readonly start: number | null;
      readonly items: readonly (readonly Block[])[];
    }
  | {
      readonly kind: "table";
      readonly align: readonly Align[];
      readonly head: readonly (readonly Inline[])[];
      readonly rows: readonly (readonly (readonly Inline[])[])[];
    };

const MAX_DEPTH = 8;
// Agents write these lines, so no pattern may backtrack: one long line would freeze the window.
const FENCE = /^ {0,3}(`{3,}|~{3,})(.*)$/s;
const HEADING = /^ {0,3}(#{1,6})\s(.*)$/s;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const ITEM = /^( *)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const QUOTE = /^ {0,3}> ?(.*)$/;
const DIVIDER_CELL = /^:?-+:?$/;

const SAFE_PROTOCOLS: ReadonlySet<string> = new Set(["http:", "https:", "mailto:"]);

/** Model text is untrusted: only absolute web and mail addresses become links. */
function isSafeHref(href: string): boolean {
  try {
    return SAFE_PROTOCOLS.has(new URL(href).protocol);
  } catch {
    return false;
  }
}

const MARKS = [
  ["**", "strong"],
  ["__", "strong"],
  ["~~", "strike"],
  ["*", "em"],
  ["_", "em"],
] as const;
const isWord = (char: string | undefined) => char !== undefined && /[\p{L}\p{N}]/u.test(char);
const isSpace = (char: string | undefined) => char === undefined || /\s/.test(char);

function fenceAt(line: string) {
  const [, marks = "", rest = ""] = FENCE.exec(line) ?? [];
  if (!marks || (marks[0] === "`" && rest.includes("`"))) return null;
  return { marks, language: rest.trim().split(/\s/, 1)[0] ?? "" };
}

/** Drops the closing marks of `## Title ##`, but not the one in `C#`. */
function headingText(raw: string): string {
  const text = raw.trim();
  let end = text.length;
  while (text[end - 1] === "#") end -= 1;
  return isSpace(text[end - 1]) ? text.slice(0, end).trim() : text;
}

const isEscape = (text: string, at: number) =>
  text[at] === "\\" && /[\\`*_~[\]()#+\-.!|>]/.test(text[at + 1] ?? "");

/** Reads the code span at `from`; `unclosed` keeps ticks with no closer from being searched twice. */
function codeAt(text: string, from: number, unclosed: Set<string>) {
  const ticks = /^`+/.exec(text.slice(from))?.[0] ?? "`";
  const inner = from + ticks.length;
  const close = unclosed.has(ticks) ? -1 : text.indexOf(ticks, inner);
  if (close >= 0) return { code: text.slice(inner, close).trim(), end: close + ticks.length };
  unclosed.add(ticks);
  return { code: null, end: inner };
}

/** Finds the closing mark, or -1: a mark still streaming in stays plain text. */
function closingMark(text: string, mark: string, from: number, unclosed: Set<string>): number {
  let at = from;
  while (at < text.length) {
    if (isEscape(text, at)) {
      at += 2;
      continue;
    }
    if (text[at] === "`") {
      at = codeAt(text, at, unclosed).end;
      continue;
    }
    const closes =
      at > from &&
      text.startsWith(mark, at) &&
      !isSpace(text[at - 1]) &&
      !(mark.length === 1 && (text[at + 1] === mark || text[at - 1] === mark)) &&
      !(mark.startsWith("_") && isWord(text[at + mark.length]));
    if (closes) return at;
    at += 1;
  }
  return -1;
}

/** Reads `[label](href)` at `from`, allowing one level of brackets inside the address. */
function linkAt(text: string, from: number) {
  const match = /^\[((?:[^[\]\\]|\\.)*)\]\(\s*((?:[^\s()]|\([^\s()]*\))+)(?:\s+"[^"]*")?\s*\)/.exec(
    text.slice(from),
  );
  return match && { label: match[1] ?? "", href: match[2] ?? "", length: match[0].length };
}

function parseInline(text: string, depth = 0): readonly Inline[] {
  const out: Inline[] = [];
  // A mark or run of ticks with no closer here has none further on either.
  const unclosed = new Set<string>();
  let plain = "";
  const flush = () => {
    if (plain) out.push({ kind: "text", text: plain });
    plain = "";
  };
  let at = 0;
  while (at < text.length) {
    const char = text[at] ?? "";
    if (isEscape(text, at)) {
      plain += text[at + 1];
      at += 2;
      continue;
    }
    if (char === "`") {
      const { code, end } = codeAt(text, at, unclosed);
      if (code === null) plain += text.slice(at, end);
      else {
        flush();
        out.push({ kind: "code", text: code });
      }
      at = end;
      continue;
    }
    const link = char === "[" && depth < MAX_DEPTH ? linkAt(text, at) : null;
    if (link) {
      const children = parseInline(link.label, depth + 1);
      flush();
      if (isSafeHref(link.href)) out.push({ kind: "link", href: link.href, children });
      else out.push(...children);
      at += link.length;
      continue;
    }
    const mark = depth < MAX_DEPTH ? MARKS.find(([m]) => text.startsWith(m, at)) : undefined;
    if (mark && !(mark[0].startsWith("_") && isWord(text[at - 1]))) {
      const [token, kind] = mark;
      const opens = !isSpace(text[at + token.length]) && !unclosed.has(token);
      const end = opens ? closingMark(text, token, at + token.length, unclosed) : -1;
      if (opens && end < 0) unclosed.add(token);
      if (end > 0) {
        flush();
        out.push({ kind, children: parseInline(text.slice(at + token.length, end), depth + 1) });
        at = end + token.length;
      } else {
        plain += token;
        at += token.length;
      }
      continue;
    }
    plain += char;
    at += 1;
  }
  flush();
  return out;
}

const cells = (line: string) =>
  line
    .trim()
    .replace(/^\||(?<!\\)\|$/g, "")
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim());

const alignOf = (cell: string): Align => {
  const [left, right] = [cell.startsWith(":"), cell.endsWith(":")];
  return left && right ? "center" : right ? "right" : left ? "left" : null;
};

function isTableStart(line: string, next: string | undefined): boolean {
  if (!line.includes("|") || !next?.includes("-")) return false;
  const divider = cells(next);
  return divider.length === cells(line).length && divider.every((cell) => DIVIDER_CELL.test(cell));
}

const startsBlock = (line: string) =>
  fenceAt(line) !== null ||
  HEADING.test(line) ||
  RULE.test(line) ||
  QUOTE.test(line) ||
  ITEM.test(line);

/** Parses the Markdown agents write. Raw HTML stays text, and an open fence runs to the end. */
export function parseMarkdown(source: string, depth = 0): readonly Block[] {
  const lines = source.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let at = 0;
  const line = () => lines[at] ?? "";

  while (at < lines.length) {
    if (!line().trim()) {
      at += 1;
      continue;
    }
    const fence = fenceAt(line());
    if (fence) {
      const { marks, language } = fence;
      const body: string[] = [];
      const closes = (text: string) => {
        const run = text.trim();
        return run.length >= marks.length && run === (marks[0] ?? "").repeat(run.length);
      };
      for (at += 1; at < lines.length && !closes(line()); at += 1) body.push(line());
      at += 1;
      blocks.push({ kind: "code", language, text: body.join("\n") });
      continue;
    }
    const heading = HEADING.exec(line());
    if (heading) {
      const [, marks = "", text = ""] = heading;
      blocks.push({
        kind: "heading",
        level: marks.length,
        children: parseInline(headingText(text)),
      });
      at += 1;
      continue;
    }
    if (RULE.test(line())) {
      blocks.push({ kind: "rule" });
      at += 1;
      continue;
    }
    if (QUOTE.test(line()) && depth < MAX_DEPTH) {
      const body: string[] = [];
      for (let quoted = QUOTE.exec(line()); quoted; quoted = QUOTE.exec(line())) {
        body.push(quoted[1] ?? "");
        at += 1;
      }
      blocks.push({ kind: "quote", children: parseMarkdown(body.join("\n"), depth + 1) });
      continue;
    }
    const first = depth < MAX_DEPTH ? ITEM.exec(line()) : null;
    if (first) {
      const base = first[1]?.length ?? 0;
      const ordered = /\d/.test(first[2] ?? "");
      const items: string[][] = [];
      while (at < lines.length) {
        const item = ITEM.exec(line());
        const indent = item?.[1]?.length ?? 0;
        if (item && indent < base + 2) {
          if (indent < base || /\d/.test(item[2] ?? "") !== ordered) break;
          items.push([item[3] ?? ""]);
        } else if (!line().trim()) {
          // A blank line ends the list unless more of it follows.
          const next = lines[at + 1] ?? "";
          if (!ITEM.test(next) && !/^\s{2,}\S/.test(next)) break;
          items.at(-1)?.push("");
        } else if (item || /^\s{2,}\S/.test(line())) {
          items.at(-1)?.push(line().slice(Math.min(base + 2, line().search(/\S/))));
        } else if (startsBlock(line())) break;
        else items.at(-1)?.push(line());
        at += 1;
      }
      blocks.push({
        kind: "list",
        start: ordered ? Number.parseInt(first[2] ?? "1", 10) : null,
        items: items.map((body) => parseMarkdown(body.join("\n"), depth + 1)),
      });
      continue;
    }
    if (isTableStart(line(), lines[at + 1])) {
      const head = cells(line()).map((cell) => parseInline(cell));
      const align = cells(lines[at + 1] ?? "").map(alignOf);
      const rows: (readonly Inline[])[][] = [];
      for (at += 2; at < lines.length && line().includes("|"); at += 1) {
        const row = cells(line());
        rows.push(head.map((_, i) => parseInline(row[i] ?? "")));
      }
      blocks.push({ kind: "table", align, head, rows });
      continue;
    }
    const text = [line().trim()];
    for (at += 1; at < lines.length; at += 1) {
      if (!line().trim() || startsBlock(line()) || isTableStart(line(), lines[at + 1])) break;
      text.push(line().trim());
    }
    blocks.push({ kind: "paragraph", children: parseInline(text.join("\n")) });
  }
  return blocks;
}
