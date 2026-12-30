/// <reference types="vite/client" />
import { expect, it } from "vitest";
import css from "./mcp.css?raw";

// Nothing here draws a ring, so this only keeps what was seen in a browser.
it("draws no focus ring round the whole Agent settings panel", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  expect(rule(".mcp-popover:focus-visible")).toMatch(/outline: none;/);
});
