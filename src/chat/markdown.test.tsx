// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ChatMarkdown } from "./ChatMarkdown";
import { parseMarkdown } from "./markdown";

afterEach(cleanup);

const show = (text: string) => render(<ChatMarkdown text={text} />).container;

describe("ChatMarkdown", () => {
  it("renders headings, nested lists, quotes and emphasis", () => {
    const root = show(
      "# Plan\n\nMake it **bold** and *soft* with `hp`.\n\n- one\n  - inner\n- two\n\n3. third\n\n> careful",
    );
    expect(screen.getByRole("heading", { name: "Plan" })).toBeTruthy();
    expect(root.querySelector("strong")?.textContent).toBe("bold");
    expect(root.querySelector("em")?.textContent).toBe("soft");
    expect(root.querySelector("code")?.textContent).toBe("hp");
    expect(root.querySelector("ul ul li")?.textContent).toBe("inner");
    expect(root.querySelector("ol")?.getAttribute("start")).toBe("3");
    expect(root.querySelector("blockquote")?.textContent).toBe("careful");
  });

  it("renders a table with its header row", () => {
    show("| Enemy | Level |\n| --- | ---: |\n| Bat | 11 |\n| A \\| B | 2 |");
    const table = within(screen.getByRole("table"));
    expect(table.getByRole("columnheader", { name: "Level" })).toBeTruthy();
    expect(table.getByRole("cell", { name: "11" })).toBeTruthy();
    expect(table.getByRole("cell", { name: "A | B" })).toBeTruthy();
  });

  it.each([
    ["a numbered item", "1. Run:\n\n   ```python\n   if a:\n     b()\n   ```", "if a:\n  b()"],
    ["a two-digit item", "10. Run:\n    ```\n    a\n    ```", "a"],
    ["the item's own line", "1. ```python\n   a\n     b\n   ```", "a\n  b"],
    ["a fence indented further", "- Run:\n\n    ```\n    a\n   b\n    ```", "a\nb"],
    ["blank lines in a row", "- Run:\n  ```\n  a\n\n\n  b\n  ```", "a\n\n\nb"],
  ])("keeps a list's code block whole and unindented: %s", (_, text, code) => {
    const [list, ...after] = parseMarkdown(text);
    expect(after).toEqual([]);
    const item = list?.kind === "list" ? list.items[0] : undefined;
    expect(item?.at(-1)).toMatchObject({ kind: "code", text: code });
  });

  it.each([
    ["```md\n    ```\n    a\n    ```\n```", "    ```\n    a\n    ```"],
    ["````md\n```\na\n```\n   ````", "```\na\n```"],
    ["```md\n~~~\n``` a\n```", "~~~\n``` a"],
  ])("closes a code block only at a fence that can end it: %s", (text, code) => {
    expect(parseMarkdown(text)).toEqual([{ kind: "code", language: "md", text: code }]);
  });

  it("nests items indented by two under a numbered item, and ends the list at plain text", () => {
    const root = show("1. one\n  - two\n    - three\n\n\n2. four\n\n\nAfter");
    expect(root.querySelector("ol > li > ul > li > ul > li")?.textContent).toBe("three");
    expect(root.querySelectorAll("ol")).toHaveLength(1);
    expect(root.querySelector("ol")?.textContent).not.toContain("After");
  });

  it("shows a fence that is still streaming as code, not prose", () => {
    const root = show('Try this:\n\n```json\n{ "hp": **40**');
    expect(root.querySelector("pre")?.textContent).toContain('{ "hp": **40**');
    expect(root.querySelector("strong")).toBeNull();
  });

  it.each([
    ["https://example.com/a_(b)", true],
    ["mailto:me@example.com", true],
    ["javascript:alert(1)", false],
    ["JaVaScRiPt:alert(1)", false],
    ["data:text/html,hi", false],
    ["file:///etc/passwd", false],
    ["//evil.example", false],
  ])("links %s only when it is safe", (url, safe) => {
    show(`See [the page](${url}).`);
    const link = screen.queryByRole("link", { name: "the page" });
    expect(link?.getAttribute("href") ?? null).toBe(safe ? url : null);
    expect(screen.getByText(/the page/)).toBeTruthy();
  });

  it("never turns model text into markup", () => {
    const root = show('<img src=x onerror="alert(1)"> <b>hi</b>');
    expect(root.querySelector("img, b")).toBeNull();
    expect(root.textContent).toContain('<img src=x onerror="alert(1)">');
  });

  it("leaves snake_case names and unmatched marks alone", () => {
    expect(show("Set max_hp_base to 2 * 3 and **wait").textContent).toBe(
      "Set max_hp_base to 2 * 3 and **wait",
    );
  });

  it.each([
    ["a heading with a long gap", `# a${" ".repeat(2000)}b`],
    ["a fence that isn't one", `${"~".repeat(2000)}\u2028\``],
    ["blank lines after an item", `- a${"\n".repeat(100_000)}  b`],
    ["marks that never close", "*a ".repeat(60_000)],
    ["marks that close too deep", "*a ".repeat(30_000) + "b* ".repeat(30_000)],
    ["closing marks of another kind", "_a ".repeat(30_000) + "b* ".repeat(30_000)],
    [
      "code ticks that never close",
      Array.from({ length: 2000 }, (_, n) => "`".repeat(n + 1)).join(" *a "),
    ],
  ])("reads long text quickly: %s", (_, line) => {
    const started = performance.now();
    parseMarkdown(line);
    expect(performance.now() - started).toBeLessThan(1000);
  });

  it("drops a heading's closing marks but keeps a name that ends in one", () => {
    show("## Notes ##\n\n## Track in C#");
    expect(screen.getAllByRole("heading").map((h) => h.textContent)).toEqual([
      "Notes",
      "Track in C#",
    ]);
  });

  it("closes inline code only at a run of the same length", () => {
    const root = show("Use `` ``` `` to open a fence, not `a``b`.");
    expect([...root.querySelectorAll("code")].map((c) => c.textContent)).toEqual(["```", "a``b"]);
    expect(root.textContent).toBe("Use ``` to open a fence, not a``b.");
  });

  it.each([
    ["` a`", " a"],
    ["`a `", "a "],
    ["`  `", "  "],
    ["`  a  `", " a "],
  ])("keeps the spaces that belong to inline code: %s", (text, code) => {
    expect(show(text).querySelector("code")?.textContent).toBe(code);
  });

  it.each([
    ["**bold and *italic***", "<strong>bold and <em>italic</em></strong>"],
    ["*italic and **bold***", "<em>italic and <strong>bold</strong></em>"],
    ["***both***", "<em><strong>both</strong></em>"],
    ["***bold** then italic*", "<em><strong>bold</strong> then italic</em>"],
    ["*one (*two*)*", "<em>one (<em>two</em>)</em>"],
    ["**5*3** and *x**2*", "<strong>5*3</strong> and <em>x**2</em>"],
    ["**HP:**10 ~~old~~", "<strong>HP:</strong>10 <s>old</s>"],
  ])("pairs nested emphasis marks: %s", (text, html) => {
    expect(show(text).querySelector("p")?.innerHTML).toBe(html);
  });

  it("stops nesting emphasis at a safe depth", () => {
    const root = show(`${"*a ".repeat(5000)}${"b* ".repeat(5000)}`);
    expect(root.querySelectorAll("em em").length).toBeGreaterThan(0);
    expect(root.querySelectorAll("em").length).toBeLessThan(10);
  });

  it.each([
    ["**outer `**` end**", "outer ** end"],
    ["*see `a*b` here*", "see a*b here"],
    ["*2\\* 3*", "2* 3"],
  ])("ends emphasis outside code and escapes: %s", (text, bold) => {
    const root = show(text);
    expect(root.querySelector("strong, em")?.textContent).toBe(bold);
    expect(root.textContent).toBe(bold);
  });
});
