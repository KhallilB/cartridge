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
    ["marks that never close", "*a ".repeat(60_000)],
    [
      "code ticks that never close",
      Array.from({ length: 300 }, (_, n) => "`".repeat(n + 1)).join(" *a "),
    ],
  ])("reads one long line quickly: %s", (_, line) => {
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
