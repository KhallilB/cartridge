// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useShortcuts } from "./useShortcuts";

afterEach(cleanup);

const keys = {
  onPalette: vi.fn(),
  onDrawer: vi.fn(),
  onDock: vi.fn(),
  onFill: vi.fn(() => true),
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

  it("fills the window with a plain F, once for each press", () => {
    render(<Page />);
    expect(press("f")).toBe(false);
    // As it is with Caps Lock on.
    expect(press("F")).toBe(false);
    expect(keys.onFill).toHaveBeenCalledTimes(2);
    for (const held of ["metaKey", "ctrlKey", "altKey", "shiftKey", "repeat", "isComposing"])
      expect(press("f", { [held]: true })).toBe(true);
    expect(keys.onFill).toHaveBeenCalledTimes(2);
    keys.onFill.mockReturnValueOnce(false);
    expect(press("f")).toBe(true);
  });

  it.each([
    ["a text box", <input key="a" />],
    ["a larger text box", <textarea key="b" />],
    ["a native list", <select key="c" />],
    ["text that can be edited", <p key="d" contentEditable suppressContentEditableWarning />],
    ["the game", <div key="e" role="application" />],
    ["a list", <div key="f" role="listbox" tabIndex={-1} />],
    ["a menu", <div key="g" role="menu" />],
    ["a dialog", <div key="h" role="dialog" />],
  ])("leaves F to %s", (_where, content) => {
    const { container } = render(<Page>{content}</Page>);
    expect(press("f", {}, container.firstElementChild as Element)).toBe(true);
    expect(keys.onFill).not.toHaveBeenCalled();
  });

  it("doesn't move panes behind a dialog", () => {
    render(
      <Page>
        <div role="dialog" />
      </Page>,
    );
    press("b", cmd);
    press("e", cmd);
    press("f");
    expect(keys.onFill).not.toHaveBeenCalled();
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
