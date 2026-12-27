// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

/** The number on each marker of the last frame, and the square it is over. */
let drawn: { n: string; x: number; y: number }[] = [];
let clearCount = 0;

beforeEach(() => {
  drawn = [];
  clearCount = 0;
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  const known: Record<string | symbol, unknown> = {
    clearRect: () => {
      clearCount += 1;
      drawn = [];
    },
    // The number of how many share a square is smaller.
    fillText: (n: string, x: number, y: number) =>
      `${known.font}`.includes("13px") && drawn.push({ n, x, y }),
  };
  const drawing = new Proxy(known, {
    get: (kept, name) => kept[name] ?? (() => ({ addColorStop: () => {} })),
  });
  const other = new Proxy({}, { get: () => () => ({ addColorStop: () => {} }) });
  const contextOf = function (this: HTMLCanvasElement, kind: string) {
    if (kind !== "2d") return null;
    return this.matches(".crt-map-canvas") ? drawing : other;
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(contextOf as never);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function start({ maps = true, configured = false } = {}) {
  const kinds = [...(maps ? ["map_view"] : []), "entity_read", "entity_edit", "byte_diff"];
  const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
  const studio = createFakeStudio({ capabilities: capabilities as never, configured });
  render(<App client={studio.client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  if (maps) {
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
  }
  return studio;
}
const rest = () => act(() => new Promise((done) => setTimeout(done, 40)));
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const mapName = () => canvas()?.getAttribute("aria-label")?.split(",")[0];
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const listed = (name: string) =>
  [...document.querySelectorAll<HTMLElement>(".crt-map-event-item")].find((each) =>
    each.textContent?.startsWith(name),
  ) as HTMLElement;
const toolbar = () =>
  within(document.querySelector(".crt-map-viewer > .crt-map-toolbar") as HTMLElement);
const pointButton = () => toolbar().getByRole("button", { name: "Point" });
const isPointing = () => pointButton().getAttribute("aria-pressed") === "true";
const view = () => (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
const seen = () => {
  const [x = 0, y = 0, zoom = 1] =
    view()
      .match(/-?[\d.]+/g)
      ?.map(Number) ?? [];
  return { x, y, box: zoom * 16 };
};
const middleOf = (x: number, y: number) => {
  const at = seen();
  return { clientX: at.x + (x + 0.5) * at.box, clientY: at.y + (y + 0.5) * at.box };
};
const mouse = { pointerId: 1, button: 0, buttons: 1 };
/** Presses the map as a hand does, with a pointer before its click. */
function click(x: number, y: number, detail = 1) {
  const at = middleOf(x, y);
  fireEvent.pointerDown(canvas(), { ...at, ...mouse });
  fireEvent.pointerUp(canvas(), { ...at, ...mouse, buttons: 0 });
  fireEvent.click(canvas(), { ...at, detail });
}
function drag(
  from: readonly [number, number],
  to: readonly [number, number],
  pointerType = "mouse",
) {
  const [a, b] = [middleOf(...from), middleOf(...to)];
  fireEvent.pointerDown(canvas(), { ...a, ...mouse, pointerType });
  fireEvent.pointerMove(canvas(), { ...b, ...mouse, pointerType });
  fireEvent.pointerUp(canvas(), { ...b, ...mouse, buttons: 0, pointerType });
  fireEvent.click(canvas(), b);
}
/** Which column each marker is in, as it can be above or below its square. */
const markers = () => {
  const { x, box } = seen();
  return drawn.map((each) => `${each.n}:${Math.round((each.x - x) / box - 0.5)}`);
};
const pointed = () =>
  screen
    .queryAllByRole("button", { name: /^Remove [①-⑨]/ })
    .map((each) => each.getAttribute("aria-label"));
const pickedName = () => document.querySelector(".crt-map-picked h3")?.textContent ?? null;
const said = () =>
  [...document.querySelectorAll(".crt-map-viewer > output")].map((el) => el.textContent).join("");
const review = () => document.querySelector(".crt-map-review");
const pressEscape = (on: Element = canvas()) => fireEvent.keyDown(on, { key: "Escape" });
const suggest = async (client: StudioClient, id: string, x: number) => {
  const edit = { schema_id: "people", entity_id: id, fields: { x: { kind: "u8", value: x } } };
  await act(async () => {
    const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, ...edit };
    await client.invokeCommand("entity_propose", asked);
  });
  await rest();
};

describe("Pointing on the map", () => {
  it("never picks or moves anyone while pointing", async () => {
    const { client, calls } = await start();
    await suggest(client, "lower:2", 10);
    fireEvent.click(pointButton());
    click(2, 4);
    click(2, 4, 2);
    fireEvent.doubleClick(canvas(), middleOf(2, 4));
    // The outline of a suggestion is only ground here.
    click(10, 3);
    click(9, 6);
    fireEvent.doubleClick(canvas(), middleOf(9, 6));
    drag([2, 4], [4, 4]);
    drag([10, 3], [9, 3]);
    drag([2, 4], [4, 4], "touch");
    for (const key of ["ArrowRight", "ArrowDown"]) fireEvent.keyDown(canvas(), { key });
    await rest();
    expect([pickedName(), review(), isPointing()]).toEqual([null, null, true]);
    expect(document.querySelector("[data-filled]")).toBeNull();
    // Someone who was picked before stays, and stays where they are.
    pressEscape();
    click(2, 4);
    await waitFor(() => expect(pickedName()).toBe("MOSS WARDEN"));
    await screen.findByRole("textbox", { name: "Down" });
    await rest();
    fireEvent.click(pointButton());
    fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    fireEvent.keyDown(mark("MOSS WARDEN"), { key: "ArrowRight" });
    drag([2, 4], [4, 4]);
    click(8, 3);
    await rest();
    expect(pickedName()).toBe("MOSS WARDEN");
    expect(screen.queryByText(/not saved/, { selector: "output" })).toBeNull();
    expect(mark("MOSS WARDEN").getAttribute("aria-label")).toContain("2 across, 4 down");
    expect(calls.filter(([name]) => name.includes("propose"))).toHaveLength(1);
    // The same key moves them once you stop.
    pressEscape();
    fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    await screen.findByText("1 change, not saved", { selector: "output" });
  });

  it("makes no pick of a press during which pointing ends, and no point where it starts", async () => {
    await start();
    fireEvent.click(pointButton());
    const at = middleOf(2, 4);
    const finish = () => {
      fireEvent.pointerUp(canvas(), { ...at, ...mouse, buttons: 0 });
      fireEvent.click(canvas(), at);
    };
    for (const end of [() => pressEscape(), () => fireEvent.click(pointButton())]) {
      if (!isPointing()) fireEvent.click(pointButton());
      fireEvent.pointerDown(canvas(), { ...at, ...mouse });
      end();
      expect(isPointing()).toBe(false);
      finish();
      await rest();
      expect([pickedName(), pointed()]).toEqual([null, []]);
    }
    fireEvent.pointerDown(canvas(), { ...at, ...mouse });
    fireEvent.click(pointButton());
    finish();
    expect([pickedName(), pointed()]).toEqual([null, []]);
  });

  it("still moves and zooms the map", async () => {
    await start();
    fireEvent.click(pointButton());
    for (let i = 0; i < 4; i++) fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    await rest();
    const before = view();
    const wheel = new WheelEvent("wheel", {
      bubbles: true,
      cancelable: true,
      deltaX: 40,
      deltaY: 0,
    });
    Object.defineProperty(wheel, "deltaX", { value: 40 });
    canvas().dispatchEvent(wheel);
    await rest();
    expect(view()).not.toBe(before);
    expect(pointed()).toEqual([]);
    click(5, 4);
    expect(pointed()).toEqual(["Remove ① 5 across, 4 down, Lower Stair"]);
  });

  it("points at someone from the list and from their button on the map, without a pick", async () => {
    await start();
    fireEvent.click(pointButton());
    fireEvent.click(listed("MOSS WARDEN"));
    fireEvent.click(mark("Person 3"), { detail: 0 });
    expect(pointed()).toEqual([
      "Remove ① MOSS WARDEN, Lower Stair",
      "Remove ② Person 3, Lower Stair",
    ]);
    expect(pickedName()).toBeNull();
    await waitFor(() => expect(markers()).toEqual(["1:2", "2:8"]));
  });

  it("works from the map's toolbar with no built-in agent, until Clear", async () => {
    await start();
    fireEvent.click(pointButton());
    click(2, 4);
    click(6, 6);
    await waitFor(() => expect(markers()).toEqual(["1:2", "2:6"]));
    expect(screen.getByLabelText<HTMLTextAreaElement>("Message").value).toBe("");
    pressEscape();
    expect(isPointing()).toBe(false);
    // They outlast the map itself.
    fireEvent.click(rail("Map"));
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(markers()).toEqual(["1:2", "2:6"]));
    fireEvent.click(screen.getByRole("button", { name: /^Remove ①/ }));
    expect(pointed()).toEqual(["Remove ② 6 across, 6 down, Lower Stair"]);
    await waitFor(() => expect(markers()).toEqual(["2:6"]));
    fireEvent.click(screen.getByRole("button", { name: "Clear points" }));
    expect(pointed()).toEqual([]);
    await waitFor(() => expect(markers()).toEqual([]));
  });

  it("says that it is on, what each point is on, how many there are and how to stop", async () => {
    await start();
    expect(said()).not.toContain("Pointing");
    fireEvent.click(pointButton());
    expect(said()).toContain("Pointing is on. Choose someone or a square. Escape stops.");
    click(2, 4);
    expect(said()).toContain("Point 1 is MOSS WARDEN. 1 of 9 points.");
    for (let x = 1; x < 9; x++) click(x, 6);
    expect(said()).toContain("Point 9 is 8 across, 6 down. 9 of 9 points.");
    click(9, 6);
    expect(pointed()).toHaveLength(9);
    expect(screen.getAllByText(/Nine points is the most/).length).toBeGreaterThan(0);
    pressEscape();
    expect(said()).toContain("Pointing is off.");
  });

  it("a point carries on when a suggestion arrives", async () => {
    const { client } = await start();
    fireEvent.click(pointButton());
    click(2, 4);
    await suggest(client, "lower:1", 4);
    expect([isPointing(), review()]).toEqual([true, null]);
    expect(markers()).toEqual(["1:2"]);
    click(4, 4);
    expect(pointed()[1]).toBe("Remove ② 4 across, 4 down, Lower Stair");
  });

  it("goes along with someone you move, and names where the game has them", async () => {
    await start();
    fireEvent.click(pointButton());
    click(2, 4);
    pressEscape();
    click(2, 4);
    await screen.findByRole("textbox", { name: "Down" });
    await rest();
    fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    await waitFor(() => expect(markers()).toEqual(["1:3"]));
  });

  it("leaves the map to you while you point, also with Follow agent on", async () => {
    const { emit } = await start();
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    for (let i = 0; i < 6; i++) fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    fireEvent.click(pointButton());
    const before = view();
    const focus = async (entity_type: string, entity_id: string) => {
      act(() => emit("agent.focus", { entity_type, entity_id, summary: "" }));
      await rest();
      expect([view(), mapName(), isPointing()]).toEqual([before, "Map of Lower Stair", true]);
    };
    await focus("people", "lower:2");
    await focus("people", "hold:1");
    await focus("enemies", "1");
    pressEscape();
    act(() => emit("agent.focus", { entity_type: "people", entity_id: "hold:1", summary: "" }));
    await waitFor(() => expect(mapName()).toBe("Map of Hold"));
  });

  it("stops when the map closes, and asks for no frames at rest", async () => {
    await start();
    fireEvent.click(pointButton());
    click(2, 4);
    await rest();
    const asked = vi.spyOn(window, "requestAnimationFrame");
    await rest();
    expect(asked).not.toHaveBeenCalled();
    fireEvent.click(rail("Map"));
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(isPointing()).toBe(false));
  });

  it("shows neither the map nor Point for a game without maps", async () => {
    await start({ maps: false, configured: true });
    expect(screen.queryByRole("button", { name: "Point" })).toBeNull();
    fireEvent.click(rail("Map"));
    await rest();
    expect(document.querySelector(".crt-map-viewer")).toBeNull();
    expect(screen.queryByRole("button", { name: "Point" })).toBeNull();
    const box = screen.getByLabelText<HTMLTextAreaElement>("Message");
    fireEvent.change(box, { target: { value: "@", selectionStart: 1 } });
    await rest();
    expect(screen.queryByText("Point on the map")).toBeNull();
  });

  it("turns Point off on a map whose marks cannot be read", async () => {
    const kinds = ["map_view", "entity_read", "entity_edit", "byte_diff"];
    const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
    const studio = createFakeStudio({ capabilities: capabilities as never, configured: true });
    let failMap: string | null = "hold";
    const client: StudioClient = {
      ...studio.client,
      invokeCommand: async (name, params) => {
        if (name === "map_look" && params.map_id === failMap)
          throw { code: "UNREADABLE", message: "corrupt marks" };
        return studio.client.invokeCommand(name, params);
      },
    };
    render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await waitFor(() =>
      expect(
        within(screen.getByRole("main", { name: "Agent chat" })).getByRole("button", {
          name: "Point",
        }),
      ).toBeTruthy(),
    );
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    // Start pointing on a readable map, then switch to one whose marks cannot be read.
    fireEvent.click(pointButton());
    expect(isPointing()).toBe(true);
    fireEvent.click(pointButton());
    click(5, 7);
    fireEvent.click(await screen.findByRole("button", { name: "Go to Hold" }));
    await waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain("Map of Hold"));
    await screen.findByText(/can't be shown: corrupt marks/);
    expect(isPointing()).toBe(false);
    expect(pointButton().getAttribute("aria-disabled")).toBe("true");
    expect(pointButton().getAttribute("aria-description")).toBeTruthy();
    // Clicking the disabled Point button does not turn pointing on.
    fireEvent.click(pointButton());
    expect(isPointing()).toBe(false);
    // Also check Composer's Point button is off when this unreadable map is open.
    const chatPoint = within(screen.getByRole("main", { name: "Agent chat" })).getByRole("button", {
      name: "Point",
    });
    expect(chatPoint.getAttribute("aria-disabled")).toBe("true");
    // Now start pointing on Lower Stair and switch straight to Hold via map chooser: must exit pointing.
    failMap = "hold";
    const mapInput = screen.getByRole<HTMLInputElement>("combobox", { name: "Map" });
    mapInput.focus();
    fireEvent.input(mapInput, { target: { value: "Lower" }, inputType: "insertText" });
    fireEvent.click(await screen.findByRole("option", { name: "Lower Stair" }));
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    expect(pointButton().getAttribute("aria-disabled")).not.toBe("true");
    fireEvent.click(pointButton());
    expect(isPointing()).toBe(true);
    mapInput.focus();
    fireEvent.input(mapInput, { target: { value: "Hold" }, inputType: "insertText" });
    fireEvent.click(await screen.findByRole("option", { name: "Hold" }));
    await screen.findByText(/can't be shown: corrupt marks/);
    expect(isPointing()).toBe(false);
    expect(canvas()?.getAttribute("data-pointing")).toBe("false");
    expect(screen.queryByText("Click a person or a square")).toBeNull();
    expect(pointButton().getAttribute("aria-disabled")).toBe("true");
    // Switching back from Hold to Lower Stair keeps pointing off.
    mapInput.focus();
    fireEvent.input(mapInput, { target: { value: "Lower" }, inputType: "insertText" });
    fireEvent.click(await screen.findByRole("option", { name: "Lower Stair" }));
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    expect(isPointing()).toBe(false);
    expect(canvas()?.getAttribute("data-pointing")).toBe("false");
    expect(pointButton().getAttribute("aria-disabled")).not.toBe("true");
  });

  it("matches Point disabled reason in MapViewer and Composer for oversized maps and art errors", async () => {
    const kinds = ["map_view", "entity_read", "entity_edit", "byte_diff"];
    const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
    const studio = createFakeStudio({ capabilities: capabilities as never, configured: true });
    let mode: "oversized" | "artError" = "oversized";
    const client: StudioClient = {
      ...studio.client,
      invokeCommand: async (name, params) => {
        const isHoldArt =
          name === "entity_get" && params.schema_id === "maps" && params.entity_id === "hold";
        if (mode === "oversized") {
          if (isHoldArt) {
            const reply = (await studio.client.invokeCommand(name, params)) as {
              record: { fields: Record<string, { kind: string; value: unknown }> };
            };
            // 129 metatiles wide exceeds MAX_LOOK_SIDE (128).
            return {
              ...reply,
              record: {
                ...reply.record,
                fields: {
                  ...reply.record.fields,
                  width: { kind: "u16", value: 129 },
                  height: { kind: "u16", value: 1 },
                  metatile_grid: { kind: "bytes", value: new Array(129 * 2).fill(0) },
                },
              },
            };
          }
          if (name === "map_look" && params.map_id === "hold")
            throw { code: "TOO_LARGE", message: "too large" };
        } else if (isHoldArt) {
          throw { code: "IO", message: "missing tiles" };
        }
        return studio.client.invokeCommand(name, params);
      },
    };
    render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
    await screen.findByRole("main", { name: "Agent chat" });
    const chatPoint = () =>
      within(screen.getByRole("main", { name: "Agent chat" })).getByRole("button", {
        name: "Point",
      });
    await waitFor(() => expect(chatPoint()).toBeTruthy());
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    const chooseMap = async (typed: string, label: string) => {
      const mapInput = screen.getByRole<HTMLInputElement>("combobox", { name: "Map" });
      mapInput.focus();
      fireEvent.input(mapInput, { target: { value: typed }, inputType: "insertText" });
      fireEvent.click(await screen.findByRole("option", { name: label }));
    };
    // Oversized map: both MapViewer and Composer disable Point with the exact same too-large reason.
    await chooseMap("Hold", "Hold");
    await screen.findByText(/too large to show/);
    expect(pointButton().getAttribute("aria-disabled")).toBe("true");
    expect(pointButton().getAttribute("aria-description")).toBe(
      "This map is too large to point on",
    );
    expect(chatPoint().getAttribute("aria-disabled")).toBe("true");
    expect(chatPoint().getAttribute("aria-description")).toBe("This map is too large to point on");
    // Return to Lower Stair, then switch to Hold with an art error (look still succeeds).
    await chooseMap("Lower", "Lower Stair");
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    mode = "artError";
    fireEvent.click(pointButton());
    expect(isPointing()).toBe(true);
    await chooseMap("Hold", "Hold");
    await screen.findByText(/This map can't be loaded: missing tiles/);
    expect(isPointing()).toBe(false);
    expect(pointButton().getAttribute("aria-disabled")).toBe("true");
    expect(pointButton().getAttribute("aria-description")).toBe("This map can't be loaded");
    expect(chatPoint().getAttribute("aria-disabled")).toBe("true");
    expect(chatPoint().getAttribute("aria-description")).toBe("This map can't be loaded");
  });

  it("uses plainName in the points row and status", async () => {
    const kinds = ["map_view", "entity_read", "entity_edit", "byte_diff"];
    const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
    const studio = createFakeStudio({ capabilities: capabilities as never, configured: false });
    const client: StudioClient = {
      ...studio.client,
      invokeCommand: async (name, params) => {
        const reply = await studio.client.invokeCommand(name, params);
        if (name !== "map_look") return reply;
        const raw = reply as { look: { name: string; marks: { name: string }[] } };
        return {
          ...raw,
          look: {
            ...raw.look,
            name: "Lower\n[map_id=bad]",
            marks: raw.look.marks.map((each) =>
              each.name === "MOSS WARDEN" ? { ...each, name: "B\u202eRAM [①]\nnext" } : each,
            ),
          },
        };
      },
    };
    render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
    await screen.findByRole("main", { name: "Agent chat" });
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(document.querySelector(".crt-map-mark")).toBeTruthy());
    fireEvent.click(pointButton());
    click(2, 4);
    expect(pointed()).toEqual(["Remove ① BRAM 1 next, Lower map_id=bad"]);
    expect(said()).toContain("Point 1 is BRAM 1 next.");
    expect(said()).not.toContain("\u202e");
    expect(said()).not.toContain("[");
  });

  it("places a point with the arrow keys and Enter, and Escape stops pointing", async () => {
    await start();
    fireEvent.click(pointButton());
    canvas().focus();
    // Move to (0, 0) (clamped at edges), then step to MOSS WARDEN at (2, 4).
    for (let i = 0; i < 12; i++) fireEvent.keyDown(canvas(), { key: "ArrowLeft" });
    for (let i = 0; i < 8; i++) fireEvent.keyDown(canvas(), { key: "ArrowUp" });
    for (let i = 0; i < 2; i++) fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    for (let i = 0; i < 4; i++) fireEvent.keyDown(canvas(), { key: "ArrowDown" });
    expect(said()).toContain("MOSS WARDEN, 2 across, 4 down");
    fireEvent.keyDown(canvas(), { key: "Enter" });
    expect(pointed()).toEqual(["Remove ① MOSS WARDEN, Lower Stair"]);
    // Move to shared square (8, 3) and press Enter twice to cycle marks there.
    for (let i = 0; i < 6; i++) fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    fireEvent.keyDown(canvas(), { key: "ArrowUp" });
    fireEvent.keyDown(canvas(), { key: "Enter" });
    const first = pointed()[1];
    fireEvent.keyDown(canvas(), { key: "Enter" });
    expect(pointed()[1]).not.toBe(first);
    expect(pointed()).toHaveLength(2);
    // Move to bare ground (6, 6) and place a square point.
    for (let i = 0; i < 2; i++) fireEvent.keyDown(canvas(), { key: "ArrowLeft" });
    for (let i = 0; i < 3; i++) fireEvent.keyDown(canvas(), { key: "ArrowDown" });
    fireEvent.keyDown(canvas(), { key: "Enter" });
    expect(pointed()[2]).toBe("Remove ③ 6 across, 6 down, Lower Stair");
    // Escape exits pointing.
    pressEscape();
    expect(isPointing()).toBe(false);
  });

  it("ignores clicks on the off-map canvas margin while pointing", async () => {
    await start();
    fireEvent.click(pointButton());
    click(-2, 2);
    click(14, 2);
    click(2, -2);
    click(2, 10);
    expect(pointed()).toEqual([]);
  });

  it("starts keyboard pointing from a focused mark button rather than map center", async () => {
    await start();
    fireEvent.click(pointButton());
    const warden = mark("MOSS WARDEN");
    warden.focus();
    fireEvent.keyDown(warden, { key: "ArrowRight" });
    fireEvent.keyDown(canvas(), { key: "Enter" });
    expect(pointed()).toEqual(["Remove ① 3 across, 4 down, Lower Stair"]);
  });

  it("does not repaint synchronously on unrelated mapStore dispatches when pointing is off", async () => {
    await start();
    await rest();
    const before = clearCount;
    fireEvent.pointerMove(canvas(), middleOf(6, 6));
    fireEvent.pointerLeave(canvas());
    expect(clearCount).toBe(before);
  });
});
