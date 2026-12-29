// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

/** The space of the panels, and of the map in its own panel. */
const [WIDE, HIGH, BODY_W, BODY_H] = [1392, 828, 400, 700];
/** What the window leaves for the panels now. */
let panes = { w: WIDE, h: HIGH };
const told = new Set<() => void>();
function resizeTo(width: number, w: number, h = HIGH) {
  panes = { w, h };
  window.innerWidth = width;
  act(() => {
    window.dispatchEvent(new Event("resize"));
    for (const tell of told) tell();
  });
}
const isSpread = () => shell().hasAttribute("data-filled");
const px = (value: string) => Number.parseFloat(value);
function stubLayout() {
  const read = (el: Element, side: "w" | "h") => {
    const isWide = side === "w";
    if (el.classList.contains("ws-panes")) return isWide ? panes.w : panes.h;
    if (el.classList.contains("crt-map-body"))
      return isWide ? (isSpread() ? panes.w : BODY_W) : BODY_H;
    if (!el.classList.contains("crt-map-stage")) return 0;
    const body = el.parentElement as HTMLElement;
    return px(body.style.getPropertyValue(`--crt-stage-${side}`)) || 0;
  };
  const get = (side: "w" | "h") =>
    function (this: Element) {
      return read(this, side);
    };
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(get("w"));
  vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(get("h"));
}

beforeEach(() => {
  window.innerWidth = 1440;
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  panes = { w: WIDE, h: HIGH };
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(readonly tell: () => void) {}
      observe(el: Element) {
        if (el.matches(".ws-panes")) told.add(this.tell);
      }
      unobserve() {}
      disconnect() {
        told.delete(this.tell);
      }
    },
  );
  stubLayout();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const shell = () => document.querySelector(".ws-panes") as HTMLElement;
const byId = (id: string) => document.getElementById(id) as HTMLElement;
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const chat = () => screen.getByRole("main", { name: "Agent chat" });
const message = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
const fillButton = () => screen.getByRole("button", { name: "Fill the window" });
// jsdom knows only the attribute.
const isOut = (el: Element | null | undefined) => el?.hasAttribute("inert");
const isFull = () => {
  const full = isSpread();
  // The button says it, and the game is out of reach, for as long as it is.
  expect(fillButton().getAttribute("aria-pressed")).toBe(`${full}`);
  expect(isOut(byId("ws-dock"))).toBe(full);
  return full;
};
const pickedName = () => document.querySelector(".crt-map-picked h3")?.textContent;
const key = (name: string, on: Element = document.activeElement ?? document.body, more = {}) =>
  fireEvent.keyDown(on, { key: name, ...more });
const row = (name: RegExp) =>
  waitFor(() => {
    const found = within(document.querySelector(".crt-map-sidebar") as HTMLElement)
      .getAllByRole("button", { name })
      .find((button) => button.matches(".crt-map-event-item"));
    if (!found) throw new Error(`no row for ${name}`);
    return found;
  });

async function openMap(play = false) {
  const kinds = ["map_view", "entity_read", "entity_edit", ...(play ? ["playtest"] : [])];
  const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
  const studio = createFakeStudio({ capabilities: capabilities as never });
  const asked: string[] = [];
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) => {
      asked.push(name);
      return studio.client.invokeCommand(name, params);
    },
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  fireEvent.click(rail("Map"));
  await row(/MOSS WARDEN/);
  return { ...studio, asked };
}
async function playGame(runningRev: () => number | null) {
  const dock = within(byId("ws-dock"));
  fireEvent.click(await dock.findByRole("button", { name: "Play" }));
  await waitFor(() => expect(runningRev()).toBe(0));
  return dock.findByRole("application");
}
async function pick() {
  fireEvent.click(await row(/MOSS WARDEN/));
  await screen.findByRole("region", { name: "On the map" });
}
const box = async (name: string) =>
  within(await screen.findByRole("region", { name: "On the map" })).findByRole<HTMLInputElement>(
    "textbox",
    { name },
  );
async function type(name: string, value: string) {
  const input = await box(name);
  input.focus();
  fireEvent.change(input, { target: { value } });
  await screen.findByText("1 change, not saved", { selector: "output" });
}

// Lower Stair is 12 by 8 squares, and the camera rests on the middle of all of it.
const on = (x: number, y: number) => {
  const zoom = px(document.querySelector(".crt-map-zoom span")?.textContent?.split("·")[1] ?? "");
  const [, left = 0, top = 0] =
    /translate\((-?[\d.]+)px, (-?[\d.]+)px\)/.exec(
      (document.querySelector(".crt-map-marks") as HTMLElement).style.transform,
    ) ?? [];
  const at = (corner: string | number, square: number) =>
    Number(corner) + (square + 0.5) * 16 * zoom;
  return { clientX: at(left, x), clientY: at(top, y) };
};
const click = (x: number, y: number, detail = 1) =>
  fireEvent.click(canvas(), { ...on(x, y), detail });
function twice(x: number, y: number) {
  click(x, y);
  click(x, y, 2);
  fireEvent.doubleClick(canvas(), { ...on(x, y), detail: 2 });
}
/** Lets the camera take its new place, which it does a frame later. */
const still = () => act(() => new Promise((done) => setTimeout(done, 50)));
const pointer = { pointerId: 1 };
const press = (x: number, y: number) =>
  fireEvent.pointerDown(canvas(), { ...pointer, ...on(x, y) });
const move = (x: number, y: number) =>
  fireEvent.pointerMove(canvas(), { ...pointer, buttons: 1, ...on(x, y) });
const stands = () => document.querySelector(".crt-map-picked p")?.textContent;

describe("Full window", () => {
  it("fills the window with F, the button or a double click on empty ground", async () => {
    await openMap();
    expect(isFull()).toBe(false);
    const ways = [() => key("f"), () => fireEvent.click(fillButton()), () => twice(5, 6)];
    for (const go of ways) {
      go();
      expect(isFull()).toBe(true);
      await still();
      go();
      expect(isFull()).toBe(false);
      await still();
    }
  });

  it("keeps the pick through a double click", async () => {
    await openMap();
    await pick();
    await type("Sight", "6");
    twice(5, 6);
    expect([isFull(), pickedName()]).toEqual([true, "MOSS WARDEN"]);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect((await box("Sight")).value).toBe("6");
  });

  it("does nothing on a double click that is on someone, or ends a pan", async () => {
    await openMap();
    twice(2, 4);
    expect([isFull(), pickedName()]).toEqual([false, "MOSS WARDEN"]);
    // The first of the two clicks was on them.
    click(2, 4);
    click(5, 6, 2);
    fireEvent.doubleClick(canvas(), on(5, 6));
    expect(isFull()).toBe(false);
    click(5, 6);
    press(5, 6);
    move(7, 6);
    fireEvent.pointerUp(canvas(), { ...pointer, ...on(7, 6) });
    click(7, 6, 2);
    fireEvent.doubleClick(canvas(), on(7, 6));
    expect(isFull()).toBe(false);
  });

  it("does not fill the window while you type F, or in the game, a list or a dialog", async () => {
    const { runningRev } = await openMap(true);
    const game = await playGame(runningRev);
    for (const place of [message(), screen.getByRole("combobox", { name: "Map" }), game]) {
      place.focus();
      key("f", place);
      expect(isFull()).toBe(false);
    }
    canvas().focus();
    for (const more of [{ repeat: true }, { ctrlKey: true }, { metaKey: true }]) {
      key("f", canvas(), more);
      expect(isFull()).toBe(false);
    }
    fireEvent.click(screen.getByRole("button", { name: "Find record" }));
    key("f", await screen.findByRole("dialog"));
    expect(isSpread()).toBe(false);
  });

  it("fills nothing while another tool is open, or none", async () => {
    await openMap();
    fireEvent.click(rail("Records"));
    expect(key("f", document.body)).toBe(true);
    fireEvent.click(rail("Records"));
    expect(key("f", document.body)).toBe(true);
    expect(isSpread()).toBe(false);
    fireEvent.click(rail("Map"));
    await row(/MOSS WARDEN/);
    expect(isFull()).toBe(false);
  });

  it("Escape cancels a drag first, then leaves full window, then clears the pick", async () => {
    await openMap();
    await pick();
    key("f", canvas());
    await still();
    press(2, 4);
    move(4, 4);
    expect(stands()).toBe("4 across, 4 down");
    const seen = () => [stands(), isFull(), pickedName(), byId("ws-drawer").hidden];
    const HOME = "2 across, 4 down";
    const back = () => {
      key("Escape");
      const after = seen();
      for (let i = 0; i < 3; i++) key("Escape", undefined, { repeat: true });
      // Held down, it goes no further.
      expect(seen()).toEqual(after);
      return after;
    };
    expect(back()).toEqual([HOME, true, "MOSS WARDEN", false]);
    expect(back()).toEqual([HOME, false, "MOSS WARDEN", false]);
    expect(back()).toEqual([undefined, false, undefined, false]);
    key("Escape");
    expect(byId("ws-drawer").hidden).toBe(true);
  });

  it("Escape leaves the review after a drag and before full window", async () => {
    const { client, headRev } = await openMap();
    await pick();
    const ref = {
      schema_id: "people",
      entity_id: "lower:1",
      fields: { x: { kind: "u8", value: 4 } },
    };
    await act(async () => {
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: headRev(), ...ref };
      await client.invokeCommand("entity_propose", asked);
    });
    key("f", canvas());
    await still();
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    const review = () => screen.queryByRole("region", { name: "Review" });
    const across = await within(
      await screen.findByRole("region", { name: "Review" }),
    ).findByRole<HTMLInputElement>("textbox", { name: "Across" });
    await waitFor(() =>
      expect(document.querySelector(".crt-map-mark[aria-description]")).toBeTruthy(),
    );
    press(4, 4);
    move(6, 5);
    key("Escape");
    fireEvent.pointerUp(canvas(), { ...pointer, ...on(6, 5) });
    // Only the drag is over, and nothing of it is kept.
    expect([review() !== null, isFull(), across.value]).toEqual([true, true, "4"]);
    press(4, 4);
    move(6, 5);
    fireEvent.pointerUp(canvas(), { ...pointer, ...on(6, 5) });
    await waitFor(() => expect(across.value).toBe("6"));
    key("Escape");
    expect([review(), isFull(), pickedName()]).toEqual([null, true, "MOSS WARDEN"]);
    key("Escape");
    expect([isFull(), pickedName()]).toEqual([false, "MOSS WARDEN"]);
    key("Escape");
    expect([pickedName(), byId("ws-drawer").hidden]).toEqual([undefined, false]);
    key("Escape");
    expect(byId("ws-drawer").hidden).toBe(true);
  });

  it("goes back the same steps with Escape from the message box, and keeps its focus", async () => {
    await openMap();
    await pick();
    key("f", canvas());
    message().focus();
    key("Escape");
    expect([isFull(), pickedName()]).toEqual([false, "MOSS WARDEN"]);
    key("Escape");
    expect([pickedName(), byId("ws-drawer").hidden]).toEqual([undefined, false]);
    expect(document.activeElement).toBe(message());
    key("Escape");
    expect(byId("ws-drawer").hidden).toBe(true);
  });

  it("keeps the message text and chat position across the switch", async () => {
    await openMap();
    await pick();
    await type("Sight", "6");
    fireEvent.change(message(), { target: { value: "Make him loo" } });
    const scroller = document.querySelector(".crt-chat-scroll") as HTMLElement;
    scroller.scrollTop = 120;
    message().focus();
    const parts = () => [chat(), message(), scroller, canvas(), byId("ws-dock"), byId("ws-drawer")];
    const before = [...parts(), await box("Sight")];
    for (const full of [true, false]) {
      fireEvent.click(fillButton());
      expect(isFull()).toBe(full);
      expect([...parts(), await box("Sight")]).toEqual(before);
      for (const [i, el] of parts().entries()) expect(el).toBe(before[i]);
      expect([message().value, scroller.scrollTop]).toEqual(["Make him loo", 120]);
      expect(document.activeElement).toBe(message());
      expect((await box("Sight")).value).toBe("6");
    }
  });

  it("goes on with a drag across the switch", async () => {
    await openMap();
    await pick();
    press(2, 4);
    move(4, 4);
    key("f", canvas());
    expect(isFull()).toBe(true);
    await still();
    move(6, 5);
    expect(stands()).toBe("6 across, 5 down");
    fireEvent.pointerUp(canvas(), { ...pointer, ...on(6, 5) });
    expect((await box("Across")).value).toBe("6");
  });

  it("keeps what floats over the map from an agent while the pointer is on it", async () => {
    const { emit } = await openMap();
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    fireEvent.click(fillButton());
    const settle = () => act(() => new Promise((done) => setTimeout(done, 40)));
    for (const on of [message(), canvas(), await row(/MOSS WARDEN/)]) {
      fireEvent.pointerOver(on);
      act(() => emit("ui.navigate", { pane: "changes" }));
      await settle();
      expect(isFull()).toBe(true);
    }
    // The rail stays where it is.
    fireEvent.pointerOver(rail("Map"));
    await settle();
    expect(isSpread()).toBe(false);
    expect(byId("ws-drawer").getAttribute("aria-label")).toBe("Changes panel");
  });

  it("keeps the game running", async () => {
    const { asked, runningRev } = await openMap(true);
    const game = await playGame(runningRev);
    const before = asked.length;
    for (const full of [true, false]) {
      fireEvent.click(fillButton());
      expect(isFull()).toBe(full);
      expect(within(byId("ws-dock")).getByRole("application")).toBe(game);
      expect(byId("ws-dock").hidden).toBe(false);
    }
    expect(asked.slice(before).filter((name) => name.startsWith("emu_"))).not.toContain(
      "emu_pause",
    );
  });

  it("can't Tab into what the map covers", async () => {
    await openMap(true);
    const [dock, side, game] = ["ws-dock", "ws-drawer-handle", "ws-dock-handle"].map(byId);
    for (const covered of [dock, side, game]) {
      const inside = covered === dock ? dock?.querySelector("button") : covered;
      inside?.focus();
      expect(document.activeElement).toBe(inside);
      key("f", document.body);
      expect([dock, side, game].map(isOut)).toEqual([true, true, true]);
      expect(document.activeElement).toBe(byId("ws-drawer"));
      key("f", document.body);
      expect([dock, side, game].map(isOut)).toEqual([false, false, false]);
    }
    expect(chat().closest("[inert]")).toBeNull();
  });

  describe("leaves full window when another tool opens or a version is loaded", () => {
    it("ends it for another tool, and for the map after that", async () => {
      await openMap();
      key("f", document.body);
      expect(isFull()).toBe(true);
      fireEvent.click(rail("Records"));
      expect(isSpread()).toBe(false);
      fireEvent.click(rail("Map"));
      await row(/MOSS WARDEN/);
      expect(isFull()).toBe(false);
    });

    it("stays for a save, and ends to load what was saved", async () => {
      const { runningRev } = await openMap(true);
      await playGame(runningRev);
      await pick();
      await type("Sight", "6");
      key("f", canvas());
      const map = within(byId("ws-drawer").querySelector(".crt-map-foot") as HTMLElement);
      const save = () => map.getByRole("button", { name: "Save" });
      await waitFor(() => expect(save().getAttribute("aria-disabled")).not.toBe("true"));
      fireEvent.click(save());
      const load = await map.findByRole("button", { name: "Load this version" });
      expect(isFull()).toBe(true);
      fireEvent.click(load);
      expect(isFull()).toBe(false);
      await waitFor(() => expect(runningRev()).toBe(1));
    });
  });

  it("shows the game with ⌘E from a full window, and says it is hidden until then", async () => {
    await openMap(true);
    key("f", document.body);
    expect(screen.getByRole("button", { name: "Show emulator" })).toBeTruthy();
    key("e", document.body, { metaKey: true });
    expect([isFull(), byId("ws-dock").hidden]).toEqual([false, false]);
    expect(screen.getByRole("button", { name: "Hide emulator" })).toBeTruthy();
  });

  it("closes the map from a full window, and opens it in its place again", async () => {
    await openMap();
    key("f", document.body);
    fireEvent.click(screen.getByRole("button", { name: "Close side panel" }));
    expect([isSpread(), byId("ws-drawer").hidden, isOut(byId("ws-dock"))]).toEqual([
      false,
      true,
      false,
    ]);
    fireEvent.click(rail("Map"));
    expect(isFull()).toBe(false);
  });

  it("lays the map out over the whole window, clear of the chat and the editor", async () => {
    await openMap();
    key("f", document.body);
    const centre = document.querySelector(".ws-centre") as HTMLElement;
    const { left, top, width, height } = centre.style;
    expect([left, top, width, height]).toEqual(["12px", "416px", "400px", "400px"]);
    const body = document.querySelector(".crt-map-body") as HTMLElement;
    expect(body.dataset.editor).toBe("over");
    expect(body.style.getPropertyValue("--crt-stage-w")).toBe(`${WIDE}px`);
    act(() => void fireEvent.click(fillButton()));
    expect(centre.getAttribute("style") || "").not.toMatch(/left|width/);
    expect(body.dataset.editor).toBe("under");
  });

  it("isn't there without room for it, and ends when the window gets too small", async () => {
    await openMap();
    const button = () => screen.queryByRole("button", { name: "Fill the window" });
    key("f", document.body);
    expect(isFull()).toBe(true);
    // The least that will do, and then less.
    resizeTo(1100, 832, 552);
    expect(isFull()).toBe(true);
    resizeTo(1100, 831, 552);
    expect([isSpread(), button()]).toEqual([false, null]);
    expect(key("f", document.body)).toBe(true);
    twice(5, 6);
    expect(isSpread()).toBe(false);
    // It takes a little more than that to be offered again, and it doesn't come back by itself.
    resizeTo(1100, 840, 600);
    expect(button()).toBeNull();
    resizeTo(1100, 848, 568);
    expect(isFull()).toBe(false);
    key("f", document.body);
    expect(isFull()).toBe(true);
    resizeTo(1100, 1392, 551);
    expect(isSpread()).toBe(false);
  });

  it("follows the size of the window while it fills it", async () => {
    await openMap();
    key("f", document.body);
    const centre = document.querySelector(".ws-centre") as HTMLElement;
    const at = () => [byId("ws-drawer"), centre].map((el) => px(el.style.width));
    expect([at(), px(centre.style.top)]).toEqual([[1392, 400], 416]);
    resizeTo(1300, 1252, 700);
    expect([at(), px(centre.style.top)]).toEqual([[1252, 320], 700 - 364 - 12]);
  });

  it("keeps the toolbar as it was, and the panel's borders out of the map in a narrow window", async () => {
    await openMap();
    const viewer = document.querySelector(".crt-map-viewer") as HTMLElement;
    const body = viewer.querySelector(".crt-map-body") as HTMLElement;
    const seen = () => [viewer.style.getPropertyValue("--crt-map-toolbar"), body.style.width];
    key("f", document.body);
    expect(seen()).toEqual(["calc(492px - 2 * var(--crt-pane-pad))", "1392px"]);
    resizeTo(1100, 1050, 728);
    expect(seen()).toEqual(["calc(478px - 2 * var(--crt-pane-pad))", "1048px"]);
    key("f", document.body);
    expect(seen()).toEqual(["", ""]);
  });

  it("takes the focus out of a message box that the panel comes to lie over", async () => {
    window.innerWidth = 1100;
    panes = { w: 1050, h: 728 };
    await openMap();
    for (const leave of [() => key("Escape"), () => resizeTo(850, 800, 728)]) {
      key("f", document.body);
      message().focus();
      fireEvent.change(message(), { target: { value: "Make them turn" } });
      leave();
      expect(isSpread()).toBe(false);
      expect(document.activeElement).toBe(byId("ws-drawer"));
      expect(message().value).toBe("Make them turn");
    }
  });

  /** Where everything is after each frame, which come only when asked for. */
  async function openByFrame(motion: "auto" | "reduced") {
    localStorage.setItem("cartridge.ui.motion", motion);
    let waiting = new Map<number, FrameRequestCallback>();
    let [id, now] = [0, 0];
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
      waiting.set(++id, run);
      return id;
    });
    vi.stubGlobal("cancelAnimationFrame", (asked: number) => waiting.delete(asked));
    const frame = () =>
      act(() => {
        const due = [...waiting.values()];
        waiting = new Map();
        now += 1000 / 60;
        for (const run of due) run(now);
      });
    await openMap();
    await pick();
    const settle = () => {
      for (let i = 0; i < 300 && waiting.size > 0; i++) frame();
      expect(waiting.size).toBe(0);
    };
    settle();
    const side = document.querySelector(".crt-map-sidebar") as HTMLElement;
    const centre = document.querySelector(".ws-centre") as HTMLElement;
    const seen = () => [
      ...[byId("ws-drawer").style.width, centre.style.left, centre.style.top].map(px),
      ...[centre.style.width, centre.style.height, side.style.width, side.style.height].map(px),
      ...(side.style.transform.match(/-?[\d.]+(?=px)/g) ?? []).map(Number),
    ];
    return { frame, settle, seen, waits: () => waiting.size };
  }
  const gaps = (a: readonly number[], b: readonly number[]) => a.map((v, i) => (b[i] ?? 0) - v);

  it("turns back halfway without a jump", async () => {
    const { frame, settle, seen } = await openByFrame("auto");
    const widths: string[] = [];
    const watch = () => {
      const { width } = canvas().style;
      if (widths.at(-1) !== width) widths.push(width);
    };
    watch();
    fireEvent.click(fillButton());
    // The first frame is where everything was: the panel at 492, and the chat beside it.
    const places = [seen()];
    expect(places[0]).toEqual([492, 493, 0, 478, 828, 492, 385, 0, 315]);
    const run = (frames: number) => {
      for (let i = 0; i < frames; i++) {
        frame();
        watch();
        places.push(seen());
      }
    };
    run(8);
    const steps = () => places.slice(1).map((next, i) => gaps(places[i] ?? next, next));
    const before = steps().at(-1) ?? [];
    fireEvent.click(fillButton());
    expect(isOut(byId("ws-dock"))).toBe(false);
    expect(seen()).toEqual(places.at(-1));
    run(1);
    // It keeps its speed at first, then slows down and turns.
    for (const [i, step] of (steps().at(-1) ?? []).entries()) {
      const speed = before[i] ?? 0;
      expect(Math.abs(step - speed)).toBeLessThanOrEqual(Math.abs(speed));
      if (Math.abs(speed) > 1) expect(Math.sign(step)).toBe(Math.sign(speed));
    }
    run(12);
    const back = steps().at(-1) ?? [];
    expect(back.map(Math.sign)).toEqual(before.map((step) => -Math.sign(step)));
    // Turned once more, it still ends in a filled window, and then in its own place.
    fireEvent.click(fillButton());
    settle();
    watch();
    expect(seen()).toEqual([1392, 12, 416, 400, 400, 440, 676, 940, 12]);
    fireEvent.click(fillButton());
    settle();
    watch();
    expect([isSpread(), byId("ws-drawer").style.width]).toEqual([false, ""]);
    // The canvas took its last size once each way.
    expect(widths).toEqual(["400px", "1392px", "400px"]);
  });

  it("never lays the chat out halfway between two places", async () => {
    // A browser lays out when a size is read. A chat without its height then loses its scroll.
    const { settle } = await openByFrame("auto");
    const centre = document.querySelector(".ws-centre") as HTMLElement;
    const panes = centre.parentElement as HTMLElement;
    const read: boolean[] = [];
    for (const [side, size] of Object.entries({ clientWidth: 1392, clientHeight: 828 }))
      Object.defineProperty(panes, side, {
        configurable: true,
        get() {
          read.push((panes.dataset.filled !== undefined) === (centre.style.height !== ""));
          return size;
        },
      });
    for (const _ of ["there", "back"]) {
      fireEvent.click(fillButton());
      settle();
    }
    expect(read.length).toBeGreaterThan(20);
    expect(read).not.toContain(false);
  });

  describe("in a narrow window", () => {
    const own = { left: 0, top: 0, width: 950, height: 686 };
    const floating = { left: 12, top: 468, width: 320, height: 206 };
    const centre = () => document.querySelector(".ws-centre") as HTMLElement;
    const at = () => {
      const { left, top, width, height, opacity, zIndex, pointerEvents } = centre().style;
      const box = { left: px(left), top: px(top), width: px(width), height: px(height) };
      return { box, opacity: Number(opacity || 1), isUnder: zIndex === "0", pointerEvents };
    };
    const expectDocked = () => {
      const { left, top, width, height, opacity, zIndex, pointerEvents } = centre().style;
      expect(isSpread()).toBe(false);
      expect([left, top, width, height, opacity, zIndex, pointerEvents].join("")).toBe("");
    };
    const openNarrow = async () => {
      window.innerWidth = 1000;
      panes = { w: 950, h: 686 };
      return openByFrame("auto");
    };

    it("fades the chat out below the panel and in where it floats, and back", async () => {
      const { frame, waits } = await openNarrow();
      for (const way of ["there", "back"]) {
        fireEvent.click(fillButton());
        const seen = [at()];
        while (waits() > 0 && seen.length < 300) {
          frame();
          if (isSpread()) seen.push(at());
        }
        // Over the panel, it is never larger than where it floats.
        for (const { box, isUnder } of seen) expect(box).toEqual(isUnder ? own : floating);
        const under = seen.map(({ isUnder }) => isUnder);
        const [first, last] = way === "there" ? [true, false] : [false, true];
        expect([under[0], under.at(-1)]).toEqual([first, last]);
        // It changes place once, while it can't be seen, and nothing else comes in one frame.
        const change = under.indexOf(last);
        expect(under.slice(change)).not.toContain(first);
        expect(seen[change]?.opacity).toBeLessThan(0.2);
        const ends = [seen[0], seen.at(-1)].map((end) => end?.opacity ?? 0);
        for (const opacity of ends) expect(opacity).toBeGreaterThan(0.98);
        const steps = seen.slice(1).map((next, i) => next.opacity - (seen[i]?.opacity ?? 0));
        expect(Math.max(...steps.map(Math.abs))).toBeLessThan(0.25);
        // Hardly seen, it takes no clicks from the map.
        for (const { opacity, pointerEvents } of seen)
          expect(pointerEvents).toBe(opacity < 0.5 ? "none" : "");
      }
      expectDocked();
    });

    it("turns back halfway without a jump, with its text", async () => {
      const { frame, settle } = await openNarrow();
      const [box, main] = [message(), centre()];
      fireEvent.change(box, { target: { value: "Make them turn" } });
      fireEvent.click(fillButton());
      for (let i = 0; i < 60 && at().isUnder; i++) frame();
      expect(at().isUnder).toBe(false);
      frame();
      const before = at();
      expect(before.opacity).toBeLessThan(0.5);
      fireEvent.click(fillButton());
      expect(at()).toEqual(before);
      frame();
      expect(Math.abs(at().opacity - before.opacity)).toBeLessThan(0.25);
      settle();
      expectDocked();
      expect([message(), centre()]).toEqual([box, main]);
      expect(box.value).toBe("Make them turn");
    });

    it("goes on in a window that gets wide or narrow on the way", async () => {
      const { frame, settle } = await openNarrow();
      fireEvent.click(fillButton());
      for (let i = 0; i < 60 && at().opacity > 0.4; i++) frame();
      expect(at().opacity).toBeLessThan(0.4);
      const { opacity } = at();
      resizeTo(1440, WIDE, HIGH);
      // It has another place there, but is still on its way back into sight.
      expect(at()).toEqual({
        box: expect.objectContaining({ height: expect.any(Number) }),
        opacity,
        isUnder: false,
        pointerEvents: "none",
      });
      expect(at().box.width).toBeGreaterThan(400);
      frame();
      expect(Math.abs(at().opacity - opacity)).toBeLessThan(0.25);
      resizeTo(1000, 950, 686);
      expect(at().box).toEqual(at().isUnder ? own : floating);
      expect(at().opacity).toBeLessThan(0.6);
      settle();
      expect(at()).toEqual({ box: floating, opacity: 1, isUnder: false, pointerEvents: "" });
      fireEvent.click(fillButton());
      frame();
      resizeTo(1440, WIDE, HIGH);
      settle();
      expectDocked();
      // A switch that starts in a wide window never fades.
      fireEvent.click(fillButton());
      frame();
      expect(centre().style.opacity).toBe("");
      settle();
    });
  });

  it("stops moving when the project closes", async () => {
    const { frame, waits } = await openByFrame("auto");
    fireEvent.click(fillButton());
    frame();
    expect(waits()).toBeGreaterThan(0);
    cleanup();
    expect(waits()).toBe(0);
  });

  it("switches at once with reduced motion", async () => {
    const { seen, settle } = await openByFrame("reduced");
    fireEvent.click(fillButton());
    expect(seen()).toEqual([1392, 12, 416, 400, 400, 440, 676, 940, 12]);
    settle();
    fireEvent.click(fillButton());
    expect(isSpread()).toBe(false);
    settle();
  });

  it("brings whoever is dropped under the chat back into view", async () => {
    await openMap();
    await pick();
    key("f", document.body);
    await still();
    for (let i = 0; i < 6; i++) fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    await still();
    press(2, 4);
    // To the middle of the chat, whichever square that shows.
    const at = { clientX: 212, clientY: 488 };
    fireEvent.pointerMove(canvas(), { ...pointer, buttons: 1, ...at });
    fireEvent.pointerUp(canvas(), { ...pointer, ...at });
    await still();
    const [x = 0, y = 0] = (stands()?.match(/\d+/g) ?? []).map(Number);
    // Above the chat there is more room than beside it here.
    const { clientX, clientY } = on(x, y);
    expect(clientY).toBeLessThan(404 - 40);
    expect(clientX).toBeLessThan(928);
  });
});
