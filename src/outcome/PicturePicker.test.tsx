// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { pictureClient, stubDrawing } from "../testing/fakePictures";
import { PicturePicker } from "./PicturePicker";

// jsdom has none. Newer browsers return a promise, which an effect must not pass on to React.
const scrolledTo = vi.fn(async (_cell: string | null) => {});
beforeEach(() => {
  stubDrawing();
  Element.prototype.scrollIntoView = function (this: Element) {
    return scrolledTo(this.textContent) as unknown as undefined;
  };
});
afterEach(() => {
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const NAMES = ["Hiker", "Black Belt", "Guard", "Scout", "Captain", "Warden"].map((name, value) => ({
  value,
  name,
}));

function show() {
  const { client, pictures } = pictureClient((id) => (id === 2 ? 0 : 1));
  const onPick = vi.fn();
  function Harness({ readOnly = false }: { readonly readOnly?: boolean }) {
    const [value, setValue] = useState(0);
    return (
      <PicturePicker
        label="Picture"
        set="people"
        names={NAMES}
        value={value}
        source={{ client, projectId: "p1", rev: 3 }}
        readOnly={readOnly}
        onPick={(next) => {
          onPick(next);
          setValue(next);
        }}
      />
    );
  }
  const { rerender } = render(<Harness />);
  return { onPick, pictures, lock: () => rerender(<Harness readOnly />) };
}

const control = () => screen.getByRole("button", { name: /^Picture: / });
const cell = (name: string) => screen.getByRole("option", { name });
const press = (key: string) =>
  fireEvent.keyDown(document.activeElement as Element, { key, bubbles: true });

it("chooses a picture from the grid, by pointer and by keyboard", async () => {
  const { onPick, pictures } = show();
  expect(pictures).not.toHaveBeenCalled();
  fireEvent.click(control());
  await waitFor(() => expect(document.activeElement).toBe(cell("Hiker")));
  expect(cell("Hiker").getAttribute("aria-selected")).toBe("true");
  // It opens outside the app's own theme, where a light system would make its names unreadable.
  expect(cell("Hiker").closest("[data-theme]")?.getAttribute("data-theme")).toBe("dark");
  await waitFor(() => expect(cell("Hiker").querySelector("canvas")?.width).toBe(1));
  expect(pictures.mock.calls).toEqual([
    [{ projectId: "p1", rev: 3, set: "people", ids: [0, 1, 2, 3, 4, 5] }],
  ]);
  // One that can't be read is left out, and can still be chosen by name.
  await waitFor(() => expect(cell("Guard").querySelector("canvas")).toBeNull());

  fireEvent.click(cell("Black Belt"));
  expect(onPick).toHaveBeenLastCalledWith(1);
  await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(control()));
  expect(control().textContent).toBe("Black Belt");

  // Four in a row. A step off the edge stays put.
  fireEvent.click(control());
  await waitFor(() => expect(document.activeElement).toBe(cell("Black Belt")));
  expect(scrolledTo).toHaveBeenLastCalledWith("Black Belt");
  const steps: [string, string][] = [
    ["ArrowDown", "Warden"],
    ["ArrowDown", "Warden"],
    ["ArrowRight", "Warden"],
    ["ArrowLeft", "Captain"],
    ["ArrowUp", "Hiker"],
    ["End", "Warden"],
    ["Home", "Hiker"],
    ["ArrowRight", "Black Belt"],
    ["ArrowRight", "Guard"],
  ];
  for (const [key, name] of steps) {
    press(key);
    expect(document.activeElement).toBe(cell(name));
    expect(scrolledTo).toHaveBeenLastCalledWith(name);
  }
  // Enter presses the focused button.
  act(() => (document.activeElement as HTMLElement).click());
  expect(onPick).toHaveBeenLastCalledWith(2);
  await waitFor(() => expect(document.activeElement).toBe(control()));

  fireEvent.click(control());
  await waitFor(() => expect(document.activeElement).toBe(cell("Guard")));
  press("ArrowLeft");
  press("Escape");
  await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(control()));
  expect(onPick).toHaveBeenCalledTimes(2);
});

it("gives focus back to the control when a lock closes the grid", async () => {
  const { lock } = show();
  fireEvent.click(control());
  await waitFor(() => expect(document.activeElement).toBe(cell("Hiker")));
  lock();
  await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(control()));
});
