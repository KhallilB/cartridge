// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ValueRow } from "../outcome/ValueRow";
import { pictureClient } from "../testing/fakePictures";
import {
  DOCK_ID,
  DOCK_TOGGLE_ID,
  DRAWER_ID,
  type WorkspaceLayout,
  handleId,
  isKeyboardInDrawer,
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

describe("isKeyboardInDrawer in a window that isn't active", () => {
  // WebKit matches nothing with :focus-visible there, while jsdom matches whatever has focus.
  const inactive = (selector: string) => selector.replaceAll(":focus-visible", ":not(*)");
  beforeEach(() => {
    const { matches } = Element.prototype;
    const find = Document.prototype.querySelector;
    vi.spyOn(Element.prototype, "matches").mockImplementation(function (this: Element, selector) {
      return matches.call(this, inactive(selector));
    });
    vi.spyOn(Document.prototype, "querySelector").mockImplementation(function (
      this: Document,
      selector: string,
    ) {
      return find.call(this, inactive(selector));
    });
  });
  afterEach(() => {
    vi.restoreAllMocks();
    document.body.replaceChildren();
  });

  const focusIn = (paneId: string, html: string) => {
    document.body.innerHTML = `<div id="${paneId}">${html}</div>`;
    const target = document.getElementById(paneId)?.firstElementChild as HTMLElement;
    target.focus();
    expect(document.activeElement).toBe(target);
  };

  it.each([
    "<input>",
    '<input type="search">',
    '<input type="number">',
    "<textarea></textarea>",
    '<div contenteditable="true" tabindex="0"></div>',
  ])("counts %s, which takes typed text", (html) => {
    focusIn(DRAWER_ID, html);
    expect(isKeyboardInDrawer()).toBe(true);
  });

  it.each(["<button>Go</button>", '<input type="checkbox">', '<input type="range">'])(
    "doesn't count %s",
    (html) => {
      focusIn(DRAWER_ID, html);
      expect(isKeyboardInDrawer()).toBe(false);
    },
  );

  it("doesn't count a place that only holds the focus, but does what is in it", () => {
    vi.restoreAllMocks();
    focusIn(DRAWER_ID, '<section tabindex="-1" data-focus-rest><button>Go</button></section>');
    expect(isKeyboardInDrawer()).toBe(false);
    document.querySelector("button")?.focus();
    expect(isKeyboardInDrawer()).toBe(true);
  });

  it("doesn't count a text box outside the drawer", () => {
    focusIn(DOCK_ID, "<input>");
    expect(isKeyboardInDrawer()).toBe(false);
  });
});

describe("isKeyboardInDrawer while a value is being chosen", () => {
  const names = ["Hiker", "Guard"].map((name, value) => ({ value, name }));
  const showRow = (paneId: string, picture: string | null) =>
    render(
      <section id={paneId}>
        <ValueRow
          field={{
            name: "look",
            label: "Look",
            field_type: { kind: "u8" },
            constraints: { min: 0, max: 255, readonly: false },
            display: {
              short_label: null,
              group: null,
              member: null,
              names: "looks",
              picture,
              technical: false,
            },
          }}
          base={{ kind: "u8", value: 1 }}
          value={{ kind: "u8", value: 1 }}
          names={names}
          pictures={{ client: pictureClient(() => 0).client, projectId: "p1", rev: 0 }}
          notes={[]}
          source="you"
          locked={false}
          highlight={{ has: () => false, at: null, onHover: () => {}, onFocus: () => {} }}
          onChange={() => {}}
        />
      </section>,
    );
  const open = async (role: "button" | "combobox") => {
    fireEvent.click(screen.getByRole(role));
    await waitFor(() => expect(focused()).toBe(screen.getByRole("option", { name: "Guard" })));
    // Both open outside the pane they belong to.
    expect(focused()?.closest("section")).toBeNull();
  };

  it.each([
    ["the picture grid", "looks", "button"],
    ["a short name list", null, "combobox"],
  ] as const)("counts %s when it was opened from the drawer", async (_, picture, role) => {
    showRow(DRAWER_ID, picture);
    await open(role);
    expect(isKeyboardInDrawer()).toBe(true);
    cleanup();

    showRow("chat", picture);
    await open(role);
    expect(isKeyboardInDrawer()).toBe(false);
  });
});
