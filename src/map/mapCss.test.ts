/// <reference types="vite/client" />
import { expect, it } from "vitest";
import shell from "../shell/workbench.css?raw";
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

it("lets the pointer through to whoever is under the agent's note, but not on its button", () => {
  expect(rule(".crt-map-agent")).toMatch(/pointer-events: none;/);
  expect(rule(".crt-map-agent-note")).not.toMatch(/pointer-events/);
  expect(rule(".crt-map-agent-note > .kb-button")).toMatch(/pointer-events: auto;/);
});

it("cuts off what is wider than a panel on its way, so nothing scrolls sideways", () => {
  const filled = shell.split(".ws-panes[data-filled] .ws-pane-body {")[1]?.split("}")[0];
  expect(filled).toMatch(/overflow-x: hidden;/);
});

it("gives extra scroll padding when the sticky review footer carries an alert", () => {
  expect(rule(".crt-map-scroll:has(.crt-map-review .crt-proposal-foot > .crt-slim-alert)")).toMatch(
    /scroll-padding-bottom:\s*168px;/,
  );
});

it("wraps the points bar on narrow panels so notices and remove buttons stay visible", () => {
  const bar = rule(".crt-map-points");
  expect(bar).toMatch(/flex-wrap: wrap;/);
  expect(bar).not.toMatch(/white-space: nowrap;/);
});
