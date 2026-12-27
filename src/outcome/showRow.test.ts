// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { scrollPaneTo, showRow } from "./showRow";

afterEach(() => document.body.replaceChildren());

/** A pane from 100 to 500, with the result over its top 60px and the footer over its last 50px. */
function scrolledBy(top: number, bottom: number) {
  document.body.innerHTML = `
    <div id="pane" style="overflow-y: auto">
      <form>
        <div class="crt-record-change">
          <div class="crt-result-block" style="position: sticky"></div>
          <div id="row"></div>
        </div>
        <div class="crt-inspector-foot"></div>
      </form>
    </div>`;
  return scrollBy("crt-inspector-foot", top, bottom);
}

function scrollBy(footer: string, top: number, bottom: number) {
  const place = (selector: string, from: number, to: number) => {
    const el = document.querySelector<HTMLElement>(selector) as HTMLElement;
    el.getBoundingClientRect = () => new DOMRect(0, from, 300, to - from);
    return el;
  };
  const pane = place("#pane", 100, 500);
  Object.defineProperty(pane, "scrollHeight", { value: 1000 });
  Object.defineProperty(pane, "clientHeight", { value: 400 });
  place(".crt-result-block", 100, 160);
  place(`.${footer}`, 450, 500);
  pane.scrollTop = 200;
  showRow(place("#row", top, bottom));
  return pane.scrollTop - 200;
}

/** The same pane around a suggestion, whose result scrolls away and whose own footer stays. */
function scrolledInCard(top: number, bottom: number) {
  document.body.innerHTML = `
    <div id="pane" style="overflow-y: auto">
      <article class="crt-proposal-card">
        <div class="crt-record-change">
          <div class="crt-result-block"></div>
          <div id="row"></div>
        </div>
        <div class="crt-proposal-foot"></div>
      </article>
    </div>`;
  return scrollBy("crt-proposal-foot", top, bottom);
}

describe("showRow", () => {
  it("goes by the buttons where the rest of a card's footer scrolls along", () => {
    scrolledInCard(300, 336);
    const foot = document.querySelector<HTMLElement>(".crt-proposal-foot") as HTMLElement;
    foot.innerHTML = '<div class="crt-proposal-actions"></div>';
    // It has no box of its own then.
    foot.style.display = "contents";
    foot.getBoundingClientRect = () => new DOMRect();
    const buttons = foot.firstElementChild as HTMLElement;
    buttons.getBoundingClientRect = () => new DOMRect(0, 450, 300, 50);
    const pane = document.querySelector<HTMLElement>("#pane") as HTMLElement;
    pane.scrollTop = 200;
    showRow(document.querySelector("#row") as HTMLElement);
    expect(pane.scrollTop).toBe(200);
  });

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

  it.each([
    ["beside the result", 110, 146, 0],
    ["partly under the card's footer", 430, 466, 24],
  ])("moves a suggestion's row %s only as far as it needs", (_, top, bottom, moved) => {
    expect(scrolledInCard(top, bottom)).toBe(moved);
  });
});

describe("scrollPaneTo", () => {
  /** A pane from 100 to 500, inside a drawer that could scroll too but must not. */
  function scrolledTo(top: number, bottom: number) {
    document.body.innerHTML = `
      <div id="drawer" style="overflow-y: hidden">
        <div id="pane" style="overflow-y: auto"><form></form></div>
      </div>`;
    const [drawer, pane, form] = ["#drawer", "#pane", "form"].map(
      (selector) => document.querySelector(selector) as HTMLElement,
    ) as [HTMLElement, HTMLElement, HTMLElement];
    for (const box of [drawer, pane]) {
      Object.defineProperty(box, "scrollHeight", { value: 1000 });
      Object.defineProperty(box, "clientHeight", { value: 400 });
    }
    pane.getBoundingClientRect = () => new DOMRect(0, 100, 300, 400);
    form.getBoundingClientRect = () => new DOMRect(0, top, 300, bottom - top);
    pane.scrollTop = 200;
    scrollPaneTo(form);
    expect(drawer.scrollTop).toBe(0);
    return pane.scrollTop - 200;
  }

  it.each([
    ["in plain sight", 128, 400, 0],
    ["taller than the pane, being read", 40, 900, 0],
    ["taller than the pane, starting below its top", 128, 900, 28],
    ["taller than the pane, ending above its bottom", -500, 480, -20],
    ["above the pane", 20, 60, -80],
    ["below the pane", 480, 560, 60],
  ])("moves a record %s only as far as it needs", (_, top, bottom, moved) => {
    expect(scrolledTo(top, bottom)).toBe(moved);
  });
});
