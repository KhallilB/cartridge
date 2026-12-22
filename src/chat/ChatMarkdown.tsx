import { CodeBlock, type CodeLanguage, Link } from "@kb.ui/react";
import { Fragment, type ReactNode, createElement, memo } from "react";
import { type Block, type Inline, parseMarkdown } from "./markdown";

const LANGUAGES: ReadonlySet<string> = new Set<CodeLanguage>([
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
]);
const isLanguage = (name: string): name is CodeLanguage => LANGUAGES.has(name);

type OpenLink = (href: string) => void;

function inline(nodes: readonly Inline[], onLink?: OpenLink): ReactNode {
  return nodes.map((node, i) => {
    // Parsed text has no ids, and a node never moves within its parent.
    const key = `${node.kind}-${i}`;
    switch (node.kind) {
      case "text":
        return <Fragment key={key}>{node.text}</Fragment>;
      case "code":
        return (
          <code key={key} className="crt-md-code crt-voice-counts">
            {node.text}
          </code>
        );
      case "strong":
        return <strong key={key}>{inline(node.children, onLink)}</strong>;
      case "em":
        return <em key={key}>{inline(node.children, onLink)}</em>;
      case "strike":
        return <s key={key}>{inline(node.children, onLink)}</s>;
      case "link":
        return (
          <Link
            key={key}
            href={node.href}
            target="_blank"
            rel="noreferrer noopener"
            onClick={(e) => {
              if (!onLink) return;
              e.preventDefault();
              onLink(node.href);
            }}
          >
            {inline(node.children, onLink)}
          </Link>
        );
    }
  });
}

function block(node: Block, key: string, onLink?: OpenLink): ReactNode {
  switch (node.kind) {
    case "heading":
      // The page and pane titles own levels 1 and 2.
      return createElement(
        `h${Math.min(6, node.level + 2)}`,
        { key, className: "crt-voice-names" },
        inline(node.children, onLink),
      );
    case "paragraph":
      return <p key={key}>{inline(node.children, onLink)}</p>;
    case "code":
      return (
        <CodeBlock
          key={key}
          language={isLanguage(node.language) ? node.language : "plain"}
          copyable
        >
          {node.text}
        </CodeBlock>
      );
    case "quote":
      return <blockquote key={key}>{blocks(node.children, onLink)}</blockquote>;
    case "rule":
      return <hr key={key} />;
    case "list": {
      const items = node.items.map((item, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: parsed text has no ids and never reorders.
        <li key={`${key}-${i}`}>{listItem(item, onLink)}</li>
      ));
      return node.start === null ? (
        <ul key={key}>{items}</ul>
      ) : (
        <ol key={key} start={node.start}>
          {items}
        </ol>
      );
    }
    case "table": {
      const style = (i: number) => ({ textAlign: node.align[i] ?? undefined });
      return (
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a wide table scrolls by keyboard.
        // biome-ignore lint/a11y/useSemanticElements: a fieldset would announce a form.
        <div key={key} className="crt-md-table" tabIndex={0} role="group" aria-label="Table">
          <table>
            <thead>
              <tr>
                {node.head.map((cell, i) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: parsed text has no ids and never reorders.
                  <th key={`h${i}`} scope="col" style={style(i)}>
                    {inline(cell, onLink)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {node.rows.map((row, r) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: parsed text has no ids and never reorders.
                <tr key={`r${r}`}>
                  {row.map((cell, i) => (
                    // biome-ignore lint/suspicious/noArrayIndexKey: parsed text has no ids and never reorders.
                    <td key={`c${i}`} style={style(i)}>
                      {inline(cell, onLink)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
  }
}

/** A one-line item sits directly in its bullet, without a paragraph's spacing. */
function listItem(content: readonly Block[], onLink?: OpenLink): ReactNode {
  const [first, ...rest] = content;
  if (first?.kind !== "paragraph") return blocks(content, onLink);
  return (
    <>
      {inline(first.children, onLink)}
      {blocks(rest, onLink)}
    </>
  );
}

const blocks = (nodes: readonly Block[], onLink?: OpenLink) =>
  nodes.map((node, i) => block(node, `${node.kind}-${i}`, onLink));

export interface ChatMarkdownProps {
  readonly text: string;
  /** Replaces opening the page, where the window can't open one. */
  readonly onLink?: OpenLink;
}

/** Renders an agent's reply as React elements only, so its text can never become markup. */
export const ChatMarkdown = memo(function ChatMarkdown({ text, onLink }: ChatMarkdownProps) {
  return <div className="crt-md crt-voice-reads">{blocks(parseMarkdown(text), onLink)}</div>;
});
