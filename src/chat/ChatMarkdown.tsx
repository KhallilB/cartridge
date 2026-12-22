import { CodeBlock, type CodeLanguage } from "@kb.ui/react";
import { Fragment, type ReactNode } from "react";

const KNOWN_LANGUAGES: ReadonlySet<CodeLanguage> = new Set([
  "tsx",
  "ts",
  "typescript",
  "jsx",
  "js",
  "javascript",
  "css",
  "html",
  "json",
  "md",
  "markdown",
  "bash",
  "sh",
  "shell",
  "shellscript",
  "plain",
  "text",
]);

function normalizeCodeLanguage(raw: string): CodeLanguage | undefined {
  const lower = raw.trim().toLowerCase();
  return KNOWN_LANGUAGES.has(lower as CodeLanguage) ? (lower as CodeLanguage) : undefined;
}

type Block =
  | { readonly kind: "code"; readonly language: string; readonly code: string }
  | { readonly kind: "heading"; readonly level: 1 | 2 | 3; readonly text: string }
  | { readonly kind: "hr" }
  | { readonly kind: "blockquote"; readonly lines: readonly string[] }
  | { readonly kind: "ul"; readonly items: readonly string[] }
  | { readonly kind: "ol"; readonly items: readonly string[] }
  | {
      readonly kind: "table";
      readonly headers: readonly string[];
      readonly rows: readonly (readonly string[])[];
    }
  | { readonly kind: "paragraph"; readonly text: string };

const SAFE_LINK = /^https?:\/\//i;
const TABLE_SEP = /^\s*\|?(?:\s*:?-+:?\s*\|)+\s*:?-+:?\s*\|?\s*$/;

function parseTableRow(line: string): string[] {
  return line
    .trim()
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((cell) => cell.trim());
}

/** Streaming-safe block parser: unclosed code fences render live without flicker. */
export function parseMarkdownBlocks(source: string): readonly Block[] {
  const lines = source.replaceAll("\r\n", "\n").split("\n");
  const blocks: Block[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    const fence = /^```([^\s`]*)/.exec(trimmed);
    if (fence) {
      const language = fence[1] ?? "";
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length) {
        const current = lines[i] ?? "";
        if (current.trim().startsWith("```")) {
          i += 1;
          break;
        }
        codeLines.push(current);
        i += 1;
      }
      blocks.push({ kind: "code", language, code: codeLines.join("\n") });
      continue;
    }

    if (/^(?:---|\*\*\*|___)$/.test(trimmed)) {
      blocks.push({ kind: "hr" });
      i += 1;
      continue;
    }

    const heading = /^(#{1,3})\s+(.+)$/.exec(trimmed);
    if (heading) {
      const depth = heading[1]?.length ?? 1;
      const level: 1 | 2 | 3 = depth <= 1 ? 1 : depth === 2 ? 2 : 3;
      blocks.push({ kind: "heading", level, text: heading[2] ?? "" });
      i += 1;
      continue;
    }

    if (trimmed.startsWith(">")) {
      const quoteLines: string[] = [];
      while (i < lines.length && (lines[i] ?? "").trim().startsWith(">")) {
        quoteLines.push((lines[i] ?? "").trim().replace(/^>\s?/, ""));
        i += 1;
      }
      blocks.push({ kind: "blockquote", lines: quoteLines });
      continue;
    }

    const nextLine = lines[i + 1] ?? "";
    if (trimmed.includes("|") && TABLE_SEP.test(nextLine)) {
      const headers = parseTableRow(line);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && (lines[i] ?? "").trim().includes("|")) {
        rows.push(parseTableRow(lines[i] ?? ""));
        i += 1;
      }
      blocks.push({ kind: "table", headers, rows });
      continue;
    }

    if (/^[-*]\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^[-*]\s+/.test((lines[i] ?? "").trim())) {
        items.push((lines[i] ?? "").trim().replace(/^[-*]\s+/, ""));
        i += 1;
      }
      blocks.push({ kind: "ul", items });
      continue;
    }

    if (/^\d+\.\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^\d+\.\s+/.test((lines[i] ?? "").trim())) {
        items.push((lines[i] ?? "").trim().replace(/^\d+\.\s+/, ""));
        i += 1;
      }
      blocks.push({ kind: "ol", items });
      continue;
    }

    const paraLines: string[] = [];
    while (i < lines.length) {
      const current = lines[i] ?? "";
      const curTrim = current.trim();
      if (
        !curTrim ||
        curTrim.startsWith("```") ||
        curTrim.startsWith(">") ||
        /^(#{1,3})\s+/.test(curTrim) ||
        /^(?:---|\*\*\*|___)$/.test(curTrim) ||
        /^[-*]\s+/.test(curTrim) ||
        /^\d+\.\s+/.test(curTrim)
      ) {
        break;
      }
      paraLines.push(current);
      i += 1;
    }
    blocks.push({ kind: "paragraph", text: paraLines.join("\n") });
  }

  return blocks;
}

/** Linear-time inline scanner avoids regex backtracking on partial streamed links. */
function renderInline(text: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let plain = "";
  let i = 0;

  const flushPlain = () => {
    if (plain) {
      nodes.push(<Fragment key={`p-${i}-${plain.length}`}>{plain}</Fragment>);
      plain = "";
    }
  };

  while (i < text.length) {
    const ch = text[i];

    if (ch === "`") {
      const end = text.indexOf("`", i + 1);
      if (end > i + 1 && !text.slice(i + 1, end).includes("\n")) {
        flushPlain();
        nodes.push(
          <code key={`c-${i}`} className="crt-md-code crt-voice-counts">
            {text.slice(i + 1, end)}
          </code>,
        );
        i = end + 1;
        continue;
      }
    }

    if (ch === "*" && text[i + 1] === "*") {
      const end = text.indexOf("**", i + 2);
      if (end > i + 2 && !text.slice(i + 2, end).includes("\n")) {
        flushPlain();
        nodes.push(<strong key={`b-${i}`}>{text.slice(i + 2, end)}</strong>);
        i = end + 2;
        continue;
      }
    }

    if (ch === "*") {
      const end = text.indexOf("*", i + 1);
      if (end > i + 1 && !text.slice(i + 1, end).includes("\n")) {
        flushPlain();
        nodes.push(<em key={`e-${i}`}>{text.slice(i + 1, end)}</em>);
        i = end + 1;
        continue;
      }
    }

    if (ch === "[") {
      const closeBracket = text.indexOf("]", i + 1);
      if (
        closeBracket > i + 1 &&
        text[closeBracket + 1] === "(" &&
        !text.slice(i + 1, closeBracket).includes("\n")
      ) {
        let depth = 1;
        let j = closeBracket + 2;
        let valid = true;
        while (j < text.length && depth > 0) {
          const c = text[j];
          if (c === "\n" || c === " " || c === "\t") {
            valid = false;
            break;
          }
          if (c === "(") depth += 1;
          else if (c === ")") depth -= 1;
          j += 1;
        }
        if (valid && depth === 0) {
          const label = text.slice(i + 1, closeBracket);
          const href = text.slice(closeBracket + 2, j - 1);
          flushPlain();
          if (SAFE_LINK.test(href)) {
            nodes.push(
              <a
                key={`l-${i}`}
                href={href}
                target="_blank"
                rel="noreferrer"
                className="crt-md-link"
              >
                {label}
              </a>,
            );
          } else {
            nodes.push(<Fragment key={`u-${i}`}>{label}</Fragment>);
          }
          i = j;
          continue;
        }
      }
    }

    plain += ch ?? "";
    i += 1;
  }

  flushPlain();
  return nodes;
}

export interface ChatMarkdownProps {
  readonly content: string;
}

/** Safe pure-React Markdown renderer with kbui CodeBlock highlighting and copy controls. */
export function ChatMarkdown({ content }: ChatMarkdownProps) {
  const blocks = parseMarkdownBlocks(content);
  return (
    <div className="crt-md crt-voice-reads">
      {blocks.map((block, index) => {
        const key = `${block.kind}-${index}`;
        switch (block.kind) {
          case "code":
            return (
              <div key={key} className="crt-md-codeblock">
                <CodeBlock language={normalizeCodeLanguage(block.language)} copyable>
                  {block.code}
                </CodeBlock>
              </div>
            );
          case "heading": {
            const Tag = block.level === 1 ? "h2" : block.level === 2 ? "h3" : "h4";
            return (
              <Tag key={key} className={`crt-md-h${block.level} crt-voice-names`}>
                {renderInline(block.text)}
              </Tag>
            );
          }
          case "hr":
            return <hr key={key} className="crt-md-hr" />;
          case "blockquote":
            return (
              <blockquote key={key} className="crt-md-quote">
                {block.lines.map((line, li) => (
                  <p key={`${li}-${line.slice(0, 6)}`}>{renderInline(line)}</p>
                ))}
              </blockquote>
            );
          case "ul":
            return (
              <ul key={key} className="crt-md-list">
                {block.items.map((item, li) => (
                  <li key={`${li}-${item.slice(0, 6)}`}>{renderInline(item)}</li>
                ))}
              </ul>
            );
          case "ol":
            return (
              <ol key={key} className="crt-md-list">
                {block.items.map((item, li) => (
                  <li key={`${li}-${item.slice(0, 6)}`}>{renderInline(item)}</li>
                ))}
              </ol>
            );
          case "table":
            return (
              <div key={key} className="crt-md-table-wrap">
                <table className="crt-md-table">
                  <thead>
                    <tr>
                      {block.headers.map((h, hi) => (
                        <th key={`${hi}-${h}`}>{renderInline(h)}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {block.rows.map((row, ri) => (
                      <tr key={`${ri}-${row[0] ?? ""}`}>
                        {row.map((cell, ci) => (
                          <td key={`${ci}-${cell}`}>{renderInline(cell)}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
          case "paragraph":
            return (
              <p key={key} className="crt-md-p">
                {renderInline(block.text)}
              </p>
            );
        }
      })}
    </div>
  );
}
