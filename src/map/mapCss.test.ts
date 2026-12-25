/// <reference types="vite/client" />
import { expect, it } from "vitest";
import css from "./map.css?raw";

/** What the first rule for exactly this selector says. */
const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";

// Nothing here lays anything out, so these only keep what was seen to work in a browser.
it("keeps room for a value above a tall footer, and lets the whole of it scroll", () => {
  expect(rule(".crt-map-scroll")).toMatch(/min-height: 96px;/);
  expect(rule(".crt-map-scroll")).toMatch(/flex: 1 0 0;/);
  expect(rule(".crt-map-sidebar")).toMatch(/overflow-y: auto;/);
});

it("leaves a finger on the map to the map", () => {
  expect(rule(".crt-map-canvas")).toMatch(/touch-action: none;/);
});
