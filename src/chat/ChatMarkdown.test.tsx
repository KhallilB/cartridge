// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ChatMarkdown, parseMarkdownBlocks } from "./ChatMarkdown";

afterEach(cleanup);

describe("ChatMarkdown", () => {
  it("parses headings, lists, blockquotes, tables, and unclosed streaming code fences", () => {
    const md = [
      "# Summary",
      "",
      "Use `entity_get` with **bold** and *italic*.",
      "",
      "- First item",
      "- Second item",
      "",
      "> Quote line",
      "",
      "| Col A | Col B |",
      "| --- | --- |",
      "| 1 | 2 |",
      "",
      "```rust",
      "let x = 42;",
    ].join("\n");

    const blocks = parseMarkdownBlocks(md);
    expect(blocks.map((b) => b.kind)).toEqual([
      "heading",
      "paragraph",
      "ul",
      "blockquote",
      "table",
      "code",
    ]);

    render(<ChatMarkdown content={md} />);
    expect(screen.getByRole("heading", { name: "Summary" })).toBeTruthy();
    expect(screen.getByText("entity_get")).toBeTruthy();
    expect(screen.getByText("First item")).toBeTruthy();
    expect(screen.getByText("Quote line")).toBeTruthy();
    expect(screen.getByText("Col A")).toBeTruthy();
    expect(document.body.textContent).toContain("let x = 42;");
  });

  it("refuses unsafe javascript: links and renders plain text instead", () => {
    render(<ChatMarkdown content="[Click](javascript:alert(1)) and [Safe](https://example.com)" />);
    expect(screen.queryByRole("link", { name: "Click" })).toBeNull();
    expect(document.body.textContent).toContain("Click and Safe");
    const safe = screen.getByRole("link", { name: "Safe" });
    expect(safe.getAttribute("href")).toBe("https://example.com");
  });

  it("handles long unclosed streamed links in linear time", () => {
    const partial = `[docs](https://${"a".repeat(2000)}`;
    render(<ChatMarkdown content={partial} />);
    expect(document.body.textContent).toContain("[docs](https://");
  });
});
