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

interface Opener {
  /** Where its marks sit in the output, as plain text until a closer is found. */
  readonly at: number;
  readonly from: number;
  readonly char: string;
  readonly size: number;
  readonly closes: boolean;
  left: number;
}

const isWord = (char: string | undefined) => char !== undefined && /[\p{L}\p{N}]/u.test(char);
const isSpace = (char: string | undefined) => char === undefined || /\s/.test(char);

const indentOf = (line: string) => line.search(/\S|$/);

/** Removes up to `size` leading spaces, never any text. */
const outdent = (line: string, size: number) => line.slice(Math.min(size, indentOf(line)));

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

function runLength(text: string, from: number): number {
  let end = from + 1;
  while (text[end] === text[from]) end += 1;
  return end - from;
}

const isEscape = (text: string, at: number) =>
  text[at] === "\\" && /[\\`*_~[\]()#+\-.!|>]/.test(text[at + 1] ?? "");

/** One space at both ends only separates the code from its ticks; other spaces are content. */
function codeText(raw: string): string {
  const text = raw.replace(/\n/g, " ");
  const padded = text.startsWith(" ") && text.endsWith(" ") && text.trim() !== "";
  return padded ? text.slice(1, -1) : text;
}

/** Where each length of backtick run starts, last first. */
function tickRuns(text: string): Map<number, number[]> {
  const runs = new Map<number, number[]>();
  for (const { 0: run, index } of [...text.matchAll(/`+/g)].reverse()) {
    const starts = runs.get(run.length);
    if (starts) starts.push(index);
    else runs.set(run.length, [index]);
  }
  return runs;
}

/** Reads the code span at `from`. Call it left to right, because it drops the runs it has passed. */
function codeAt(text: string, from: number, runs: Map<number, number[]>) {
  const size = runLength(text, from);
  const inner = from + size;
  const starts = runs.get(size) ?? [];
  while ((starts.at(-1) ?? inner) < inner) starts.pop();
  const close = starts.at(-1);
  if (close === undefined) return { code: null, end: inner };
  return { code: codeText(text.slice(inner, close)), end: close + size };
}

/** Whether the run of marks at `from` can start emphasis, end it, or both. */
function marksAt(text: string, from: number) {
  const char = text[from] ?? "";
  const size = runLength(text, from);
  const [before, after] = [text[from - 1], text[from + size]];
  const usable = char !== "~" || size === 2;
  const inName = (side: string | undefined) => char === "_" && isWord(side);
  return {
    char,
    size,
    opens: usable && !isSpace(after) && !inName(before),
    closes: usable && !isSpace(before) && !/[\p{Ps}\p{Pi}]/u.test(before ?? "") && !inName(after),
  };
}

const heightOf = (nodes: readonly Inline[]): number =>
  nodes.reduce((top, n) => ("children" in n ? Math.max(top, 1 + heightOf(n.children)) : top), 0);

/** Reads `[label](href)` at `from`, allowing one level of brackets inside the address. */
function linkAt(text: string, from: number) {
  const match = /^\[((?:[^[\]\\]|\\.)*)\]\(\s*((?:[^\s()]|\([^\s()]*\))+)(?:\s+"[^"]*")?\s*\)/.exec(
    text.slice(from),
  );
  return match && { label: match[1] ?? "", href: match[2] ?? "", length: match[0].length };
}

function parseInline(text: string, depth = 0): readonly Inline[] {
  const out: Inline[] = [];
  const openers: Opener[] = [];
  // Kinds of closer already known to have no opener before this place in the text.
  const searched = new Map<string, number>();
  const runs = tickRuns(text);
  let plain = "";
  const flush = () => {
    if (plain) out.push({ kind: "text", text: plain });
    plain = "";
  };
  /** Pairs a closing run with the openers before it; returns how many marks are left over. */
  const close = ({ char, size, opens }: ReturnType<typeof marksAt>, from: number): number => {
    const kind = `${char}${opens}${size % 3}`;
    let left = size;
    let i = openers.length - 1;
    while (left > 0 && i >= 0) {
      const opener = openers[i];
      if (!opener || opener.from < (searched.get(kind) ?? 0)) break;
      // CommonMark's rule of three keeps `**5*3**` one bold run.
      const odd = (opens || opener.closes) && (opener.size + size) % 3 === 0 && size % 3 !== 0;
      if (opener.char !== char || odd) {
        i -= 1;
        continue;
      }
      flush();
      const inside = out.slice(opener.at + 1);
      if (depth + heightOf(inside) >= MAX_DEPTH) {
        openers.length = 0;
        return left;
      }
      const used = Math.min(2, opener.left, left);
      opener.left -= used;
      left -= used;
      out.length = opener.at;
      // An opener with marks to spare stays, and may match this closer again.
      if (opener.left > 0) out.push({ kind: "text", text: char.repeat(opener.left) });
      else i -= 1;
      openers.length = i + 1;
      const wrap = char === "~" ? "strike" : used === 2 ? "strong" : "em";
      out.push({ kind: wrap, children: inside });
    }
    if (left > 0) searched.set(kind, from);
    return left;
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
      const { code, end } = codeAt(text, at, runs);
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
    if (depth < MAX_DEPTH && "*_~".includes(char)) {
      const run = marksAt(text, at);
      const left = run.closes ? close(run, at) : run.size;
      if (run.opens && left > 0) {
        flush();
        openers.push({ ...run, at: out.length, from: at, left });
        out.push({ kind: "text", text: char.repeat(left) });
      } else plain += char.repeat(left);
      at += run.size;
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
      const indent = indentOf(line());
      const body: string[] = [];
      const closes = (text: string) => {
        const end = fenceAt(text);
        return end?.language === "" && end.marks.startsWith(marks);
      };
      for (at += 1; at < lines.length && !closes(line()); at += 1)
        body.push(outdent(line(), indent));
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
      let content = 0;
      let strip: number | null = null;
      while (at < lines.length) {
        const item = ITEM.exec(line());
        const indent = item?.[1]?.length ?? 0;
        if (item && indent < base + 2) {
          if (indent < base || /\d/.test(item[2] ?? "") !== ordered) break;
          items.push([item[3] ?? ""]);
          content = line().length - (item[3]?.length ?? 0);
          strip = null;
        } else if (!line().trim()) {
          // Blank lines end the list unless more of it follows.
          let next = at + 1;
          while (next < lines.length && !lines[next]?.trim()) next += 1;
          if (!ITEM.test(lines[next] ?? "") && !/^\s{2,}\S/.test(lines[next] ?? "")) break;
          for (; at < next; at += 1) items.at(-1)?.push("");
          continue;
        } else if (item || /^\s{2,}\S/.test(line())) {
          // The first line under an item sets the indent, so shallower nesting still nests.
          strip ??= Math.min(content, indentOf(line()));
          items.at(-1)?.push(outdent(line(), strip));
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
