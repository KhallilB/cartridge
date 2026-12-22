// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DOCK_ID,
  DOCK_TOGGLE_ID,
  DRAWER_ID,
  type WorkspaceLayout,
  handleId,
  railButtonId,
  useWorkspaceLayout,
} from "./useWorkspaceLayout";

let layout: WorkspaceLayout;
const resize = (width: number) =>
  act(() => {
    window.innerWidth = width;
    window.dispatchEvent(new Event("resize"));
  });

beforeEach(() => {
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function Window() {
  layout = useWorkspaceLayout();
  return (
    <>
      <button type="button" id={railButtonId("bytes")}>
        Bytes
      </button>
      <button type="button" id={DOCK_TOGGLE_ID}>
        Emulator
      </button>
      <input aria-label="Message" />
      <section id={DRAWER_ID} tabIndex={-1} hidden={!layout.drawerOpen}>
        <input aria-label="In panel" />
      </section>
      {layout.drawerOpen && (
        <button type="button" id={handleId(DRAWER_ID)}>
          Resize
        </button>
      )}
      <section id={DOCK_ID} tabIndex={-1} hidden={!layout.dockOpen}>
        <input aria-label="In dock" />
      </section>
    </>
  );
}
const focus = (name: string) => act(() => screen.getByLabelText(name).focus());
const focused = () => document.activeElement;

describe("useWorkspaceLayout", () => {
  it.each([
    ["inside the panel", () => focus("In panel")],
    ["on its resize handle", () => act(() => screen.getByText("Resize").focus())],
  ])("returns focus to where it came from when it was %s", (_, move) => {
    render(<Window />);
    focus("Message");
    act(() => layout.openTool("bytes"));
    move();
    act(() => layout.closeDrawer());
    expect(focused()).toBe(screen.getByLabelText("Message"));
  });

  it("falls back to the tool's own button, and leaves focus elsewhere alone", () => {
    render(<Window />);
    act(() => layout.openTool("bytes", { focus: true }));
    expect(focused()?.id).toBe(DRAWER_ID);
    act(() => layout.closeDrawer());
    expect(focused()?.id).toBe(railButtonId("bytes"));

    act(() => layout.openTool("bytes"));
    focus("Message");
    act(() => layout.closeDrawer());
    expect(focused()).toBe(screen.getByLabelText("Message"));
  });

  it("remembers a closed dock when wide, and starts closed when narrow", () => {
    render(<Window />);
    expect(layout.dockOpen).toBe(true);
    act(() => layout.toggleDock());
    cleanup();
    render(<Window />);
    expect(layout.dockOpen).toBe(false);

    act(() => layout.openDock());
    resize(1000);
    expect(layout.dockOpen).toBe(false);
    resize(1440);
    expect(layout.dockOpen).toBe(true);
  });

  it("takes focus out of a dock that a narrower window hides", () => {
    render(<Window />);
    focus("In dock");
    resize(1000);
    expect(focused()?.id).toBe(DOCK_TOGGLE_ID);
  });

  it("shows one pane at a time when narrow, and closes only what Escape may close", () => {
    window.innerWidth = 1000;
    render(<Window />);
    act(() => layout.openTool("bytes"));
    act(() => layout.toggleDock());
    expect([layout.drawerOpen, layout.dockOpen]).toEqual([false, true]);
    expect(layout.canCloseTop).toBe(true);
    act(() => void layout.closeTop());
    expect(layout.dockOpen).toBe(false);

    resize(1440);
    expect(layout.dockOpen).toBe(true);
    expect(layout.canCloseTop).toBe(false);
    expect(layout.closeTop()).toBe(false);
  });
});
