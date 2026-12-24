// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FactList } from "./FactList";
import type { Fact } from "./facts";

afterEach(cleanup);

const HEAVY: Fact = { label: "Pace", now: "35", after: "7", opens: "pace" };
const SAME: Fact = { label: "Aim", now: "64%", after: "64%", opens: "aim" };
const linksTo = (onOpen: (field: string) => void) => ({
  labelOf: (field: string) => (field === "pace" ? "Pace bonus" : null),
  highlight: { at: null, has: () => false, onHover: () => {}, onFocus: () => {} },
  paused: false,
  onOpen,
});
const rows = () => screen.getAllByRole("listitem").map(({ textContent }) => textContent);

it("needs nothing but labels and texts", () => {
  render(<FactList facts={[HEAVY, { label: null, now: "28 days", after: "19 days" }]} compared />);
  expect(rows()).toEqual(["Pace 35 → to 7", "28 days → to 19 days"]);
  expect(screen.queryByRole("button")).toBeNull();
});

it("shows an unchanged fact once, without an arrow or a plate", () => {
  render(<FactList facts={[SAME, HEAVY]} compared />);
  expect(rows()[0]).toBe("Aim 64%");
  const plated = [...document.querySelectorAll(".crt-result-plate[data-changed]")];
  expect(plated.map(({ textContent }) => textContent)).toEqual(["7"]);
});

it("says None where the thing isn't there", () => {
  render(<FactList facts={[{ label: "Breath", now: null, after: "26" }]} compared />);
  expect(rows()).toEqual(["Breath None → to 26"]);
});

it("opens the value behind a fact, and says what it is", () => {
  const onOpen = vi.fn();
  render(<FactList facts={[HEAVY, SAME]} compared links={linksTo(onOpen)} />);
  // Nothing can be changed behind the other one.
  fireEvent.click(screen.getByRole("button", { name: "Pace 35 to 7, change pace bonus" }));
  expect(onOpen).toHaveBeenCalledWith("pace");
  expect(screen.getAllByRole("button")).toHaveLength(1);
});

it("keeps a fact's own element while it changes", () => {
  const links = linksTo(() => {});
  const { rerender } = render(<FactList facts={[SAME, { ...HEAVY, after: "35" }]} links={links} />);
  const pace = screen.getByRole("button", { name: "Pace 35, change pace bonus" });
  rerender(<FactList facts={[SAME, HEAVY]} compared links={links} />);
  expect(screen.getByRole("button", { name: /^Pace 35 to 7/ })).toBe(pace);
});

describe("when it has more lines than room", () => {
  const LINE = 20;
  const ROOM = 60;
  beforeEach(() => {
    const at = (row: Element) => [...(row.parentElement?.children ?? [])].indexOf(row);
    const sizes: Record<string, (this: HTMLElement) => number> = {
      clientHeight: () => ROOM,
      scrollHeight() {
        return this.children.length * LINE;
      },
      offsetHeight: () => LINE,
      offsetTop() {
        return at(this) * LINE;
      },
    };
    for (const [name, get] of Object.entries(sizes))
      Object.defineProperty(HTMLElement.prototype, name, { configurable: true, get });
    return () => {
      for (const name of Object.keys(sizes)) Reflect.deleteProperty(HTMLElement.prototype, name);
    };
  });
  const LABELS = ["Grip", "Wit", "Pace", "Nerve", "Shell", "Calm"];
  const factsWith = (changed: Readonly<Record<string, string>>, extra: readonly Fact[] = []) => [
    ...LABELS.map((label) => ({ label, now: "14", after: changed[label] ?? "14", opens: label })),
    ...extra,
  ];
  const list = () => screen.getByRole("list");
  /** True when the whole line is inside the list, clear of its faded edges. */
  const isSeen = (label: string) => {
    const top = LABELS.indexOf(label) * LINE - list().scrollTop;
    return top >= 0 && top + LINE <= ROOM;
  };

  it("brings the first of several changes into view, not the last line to appear", () => {
    const { rerender } = render(<FactList facts={factsWith({})} />);
    list().scrollTop = 60;
    const added = { label: "Breath", now: null, after: "26", opens: "trade" };
    rerender(<FactList facts={factsWith({ Wit: "20", Calm: "9" }, [added])} compared />);
    expect(isSeen("Wit")).toBe(true);
  });

  it("keeps the latest change in view, whatever else has changed", () => {
    const { rerender } = render(<FactList facts={factsWith({ Wit: "20" })} compared />);
    expect(isSeen("Wit")).toBe(true);
    rerender(<FactList facts={factsWith({ Wit: "20", Calm: "9" })} compared />);
    expect(isSeen("Calm")).toBe(true);
    rerender(<FactList facts={factsWith({ Wit: "21", Calm: "9" })} compared />);
    expect(isSeen("Wit")).toBe(true);
    // Put back is a change as well.
    rerender(<FactList facts={factsWith({ Wit: "21" })} compared />);
    expect(isSeen("Calm")).toBe(true);
  });

  it("stays where it was scrolled to until something changes", () => {
    const { rerender } = render(<FactList facts={factsWith({ Wit: "20" })} compared />);
    list().scrollTop = 60;
    rerender(<FactList facts={factsWith({ Wit: "20" })} compared outOfDate />);
    expect(list().scrollTop).toBe(60);
  });

  it("says at which edge there is more", () => {
    render(<FactList facts={factsWith({})} />);
    expect(list().dataset.more).toBe("below");
    fireEvent.scroll(list(), { target: { scrollTop: 30 } });
    expect(list().dataset.more).toBe("above below");
    fireEvent.scroll(list(), { target: { scrollTop: 60 } });
    expect(list().dataset.more).toBe("above");
  });
});
