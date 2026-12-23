// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { showRow } from "./showRow";

afterEach(() => document.body.replaceChildren());

/** A pane from 100 to 500, with the result over its top 60px and the footer over its last 50px. */
function scrolledBy(top: number, bottom: number) {
  document.body.innerHTML = `
    <div id="pane" style="overflow-y: auto">
      <form>
        <div class="crt-record-change">
          <div class="crt-result-block"></div>
          <div id="row"></div>
        </div>
        <div class="crt-inspector-foot"></div>
      </form>
    </div>`;
  const place = (selector: string, from: number, to: number) => {
    const el = document.querySelector<HTMLElement>(selector) as HTMLElement;
    el.getBoundingClientRect = () => new DOMRect(0, from, 300, to - from);
    return el;
  };
  const pane = place("#pane", 100, 500);
  Object.defineProperty(pane, "scrollHeight", { value: 1000 });
  Object.defineProperty(pane, "clientHeight", { value: 400 });
  place(".crt-result-block", 100, 160);
  place(".crt-inspector-foot", 450, 500);
  pane.scrollTop = 200;
  showRow(place("#row", top, bottom));
  return pane.scrollTop - 200;
}

describe("showRow", () => {
  it.each([
    ["in plain sight", 300, 336, 0],
    ["just clear of the result", 168, 204, 0],
    ["just clear of the footer", 406, 442, 0],
    ["partly under the result", 150, 186, -18],
    ["above the pane", 20, 56, -148],
    ["partly under the footer", 430, 466, 24],
    ["below the pane", 600, 636, 194],
  ])("moves a row %s only as far as it needs", (_, top, bottom, moved) => {
    expect(scrolledBy(top, bottom)).toBe(moved);
  });
});
