/// <reference types="vite/client" />
import { expect, it } from "vitest";
import css from "./result.css?raw";

/** Every rule that places the result in the Records pane, with what it says. */
const placed = [...css.matchAll(/([^{}]*)\{([^{}]*)\}/g)].flatMap(([, selector = "", body = ""]) =>
  /> \.crt-result-block\s*$/.test(selector) && /^\s*(position|top):/m.test(body) ? [body] : [],
);

// A far-away top on a result that isn't sticky moves it out of the pane and leaves a gap.
it("only gives a result its place together with how it is positioned", () => {
  expect(placed.length).toBeGreaterThan(0);
  for (const body of placed) {
    expect(body).toMatch(/^\s*top:/m);
    expect(body).toMatch(body.includes("9999") ? /position: sticky/ : /position:/);
  }
});
