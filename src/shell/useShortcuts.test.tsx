// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useShortcuts } from "./useShortcuts";

afterEach(cleanup);

const keys = {
  onPalette: vi.fn(),
  onDrawer: vi.fn(),
  onDock: vi.fn(),
  onEscape: vi.fn(() => true),
};
beforeEach(() => vi.clearAllMocks());

function Page({ children }: { children?: React.ReactNode }) {
  useShortcuts(keys);
  return <>{children}</>;
}
const press = (key: string, init: KeyboardEventInit = {}, on: Element = document.body) =>
  fireEvent.keyDown(on, { key, bubbles: true, ...init });
const cmd = { metaKey: true };

describe("useShortcuts", () => {
  it("runs each Cmd key once, and leaves held, shifted and plain keys alone", () => {
    render(<Page />);
    expect(press("k", cmd)).toBe(false);
    expect(press("b", cmd)).toBe(false);
    expect(press("e", cmd)).toBe(false);
    press("b", { ...cmd, repeat: true });
    press("b", { ...cmd, shiftKey: true });
    expect(press("b")).toBe(true);
    for (const run of [keys.onPalette, keys.onDrawer, keys.onDock]) {
      expect(run).toHaveBeenCalledTimes(1);
    }
  });

  it("doesn't move panes behind a dialog", () => {
    render(
      <Page>
        <div role="dialog" />
      </Page>,
    );
    press("b", cmd);
    press("e", cmd);
    expect(keys.onDrawer).not.toHaveBeenCalled();
    expect(keys.onDock).not.toHaveBeenCalled();
  });

  it.each([
    ["nothing is on top", <i key="a" />, 1],
    ["a dialog is open", <div key="b" role="dialog" />, 0],
    ["a list is open", <div key="c" role="listbox" tabIndex={-1} />, 0],
    [
      "a closed list is still in the page",
      <div key="d" hidden>
        <div role="listbox" tabIndex={-1} />
      </div>,
      1,
    ],
  ])("offers Escape to the window when %s", (_, content, times) => {
    render(<Page>{content}</Page>);
    expect(press("Escape")).toBe(times === 0);
    expect(keys.onEscape).toHaveBeenCalledTimes(times);
  });

  it("closes one thing for one press of Escape, and lets nobody else use the rest", () => {
    render(<Page />);
    press("Escape");
    for (let i = 0; i < 3; i++) expect(press("Escape", { repeat: true })).toBe(false);
    expect(keys.onEscape).toHaveBeenCalledTimes(1);
  });

  it("leaves Escape to the game while it has the keys", () => {
    const { container } = render(
      <Page>
        <div role="application" />
      </Page>,
    );
    for (const repeat of [false, true])
      expect(press("Escape", { repeat }, container.firstElementChild as Element)).toBe(true);
    expect(keys.onEscape).not.toHaveBeenCalled();
  });
});
