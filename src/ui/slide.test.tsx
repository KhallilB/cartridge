// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { stubMotion, stubPlaces } from "../testing/fakeMotion";
import { Glide } from "./Glide";
import { Swap } from "./Swap";
import { slide } from "./slide";
import { useMakeRoom } from "./useMakeRoom";

let motion: ReturnType<typeof stubMotion>;
const reduce = () => vi.stubGlobal("matchMedia", () => ({ matches: true }));
beforeEach(() => {
  motion = stubMotion();
});
afterEach(() => {
  cleanup();
  motion.restore();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const xs = (el: Element) =>
  motion.running(el)[0]?.frames.map(({ translate }) => Number.parseFloat(String(translate))) ?? [];

it("slides from the old place to the new one, and ends exactly there", () => {
  const el = document.createElement("div");
  slide(el, { x: 80, y: 0 }, "arrive");
  expect(xs(el)[0]).toBe(80);
  expect(xs(el).at(-1)).toBe(0);
});

it("keeps its place and its speed when it is sent back halfway", () => {
  const el = document.createElement("div");
  slide(el, { x: 80, y: 0 }, "arrive");
  const [first] = motion.running(el);
  const before = xs(el);
  if (first) first.currentTime = 100;
  // The layout has moved back by 80, so it starts 80 short of where it was seen.
  slide(el, { x: -80, y: 0 }, "press");
  expect(motion.running(el)).toHaveLength(1);
  const [start = 0, next = 0] = xs(el);
  expect(start + 80).toBeCloseTo(before[6] ?? 0, 1);
  // It was moving left, so it turns round later than one that starts there from rest.
  const resting = document.createElement("div");
  slide(resting, { x: start, y: 0 }, "press");
  expect(next).toBeLessThan((xs(resting)[1] ?? 0) - 1);
});

it("goes straight to its place with reduced motion", () => {
  reduce();
  const el = document.createElement("div");
  slide(el, { x: 80, y: 0 }, "arrive");
  expect(motion.running(el)).toEqual([]);
});

it("swaps text at once, and hides the old text from everything but the eye", async () => {
  const view = render(<Swap value="Lv 8">Lv 8</Swap>);
  view.rerender(<Swap value="Lv 9">Lv 9</Swap>);
  const [old, now] = [screen.getByText("Lv 8"), screen.getByText("Lv 9")];
  expect([old.inert, old.getAttribute("aria-hidden")]).toEqual([true, "true"]);
  expect(now.inert).toBeFalsy();
  // The number went up, so both move up.
  const ys = (el: Element) =>
    motion
      .running(el)[0]
      ?.frames.map(({ translate }) => Number(String(translate).split(" ")[1]?.replace("px", "")));
  expect(ys(old)?.at(-1)).toBe(-4);
  expect(ys(now)?.[0]).toBe(4);
  await act(async () => motion.running(old)[0]?.finish());
  expect(screen.queryByText("Lv 8")).toBeNull();
});

it("never queues: a new value takes the place of one still leaving", () => {
  const view = render(<Swap value="1">1</Swap>);
  for (const value of ["2", "3", "4", "5"]) view.rerender(<Swap value={value}>{value}</Swap>);
  expect(view.container.textContent).toMatch(/^54?$/);
});

it("swaps with nothing left behind with reduced motion", () => {
  reduce();
  const view = render(<Swap value="Lv 8">Lv 8</Swap>);
  view.rerender(<Swap value="Lv 9">Lv 9</Swap>);
  expect(view.container.textContent).toBe("Lv 9");
  expect(motion.running()).toEqual([]);
});

function List({ items }: { readonly items: readonly string[] }) {
  const box = useRef<HTMLUListElement>(null);
  useMakeRoom(box);
  return (
    <ul ref={box}>
      {items.map((item) => (
        <li key={item}>
          <button type="button">{item}</button>
        </li>
      ))}
    </ul>
  );
}
const byOrder = (el: HTMLElement) => ({
  top: el.tagName === "LI" ? [...(el.parentElement?.children ?? [])].indexOf(el) * 30 : 0,
});

it("moves the neighbours of what left, and lets the leaver be seen but not used", async () => {
  stubPlaces(byOrder);
  const view = render(<List items={["a", "b", "c"]} />);
  const c = screen.getByText("c").closest("li") as HTMLElement;
  view.rerender(<List items={["a", "c"]} />);
  act(motion.resize);
  expect(motion.running(c)[0]?.frames[0]?.translate).toBe("0px 30px");
  expect(motion.running(screen.getByText("a").closest("li"))).toEqual([]);

  // The button that left is drawn, but it can't be reached by its role, focus or a press.
  expect(screen.getByText("b").closest("li")?.inert).toBe(true);
  expect(screen.queryByRole("button", { name: "b" })).toBeNull();
  const leaving = motion.running(screen.getByText("b").closest("li"));
  await act(async () => leaving.map((one) => one.finish()));
  expect(screen.queryByText("b")).toBeNull();
});

it("lets what joins a list arrive, but not what was there from the start", () => {
  stubPlaces(byOrder);
  const item = (name: string) => screen.getByText(name).closest("li");
  const view = render(<List items={[]} />);
  view.rerender(<List items={["b"]} />);
  act(motion.resize);
  expect(motion.running()).toEqual([]);
  view.rerender(<List items={["a", "b"]} />);
  act(motion.resize);
  expect(motion.running(item("a"))[0]?.frames.map(({ opacity }) => opacity)).toContain(0);
  expect(motion.running(item("a"))[0]?.frames.at(-1)?.opacity).toBe(1);
  expect(motion.running(item("b"))[0]?.frames[0]?.translate).toBe("0px -30px");
});

it("moves nothing when only the width changed, as while a pane is dragged", () => {
  let row = 30;
  stubPlaces((el) => ({ top: (byOrder(el).top / 30) * row }));
  render(<List items={["a", "b"]} />);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(200);
  row = 50;
  act(motion.resize);
  expect(motion.running()).toEqual([]);
});

it("moves one mark from row to row, and hides it when there is none", () => {
  stubPlaces(byOrder);
  const Rows = ({ at }: { readonly at: string | null }) => (
    <ul>
      {["a", "b", "c"].map((id) => (
        <li key={id} data-at={id === at || undefined}>
          {id}
        </li>
      ))}
      <Glide to="[data-at]" />
    </ul>
  );
  const view = render(<Rows at="b" />);
  const mark = view.container.querySelector<HTMLElement>(".crt-glide") as HTMLElement;
  const state = () => [mark.style.translate, mark.hasAttribute("data-shown")];
  expect(state()).toEqual(["0px 30px", true]);
  expect(mark.getAttribute("aria-hidden")).toBe("true");
  view.rerender(<Rows at="c" />);
  expect(state()).toEqual(["0px 60px", true]);
  view.rerender(<Rows at={null} />);
  expect(state()).toEqual(["0px 60px", false]);
});
