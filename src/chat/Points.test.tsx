// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

const drawn = vi.hoisted(() => vi.fn());
vi.mock("../map/MapViewer", async (load) => {
  const real = await load<typeof import("../map/MapViewer")>();
  const MapViewer = (props: Parameters<typeof real.MapViewer>[0]) => {
    drawn();
    return real.MapViewer(props);
  };
  return { ...real, MapViewer };
});

beforeEach(() => {
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;
interface Options {
  readonly atMap?: boolean;
  readonly answer?: Answer;
  readonly configured?: boolean;
}
async function start({
  atMap = true,
  answer = (_n, _p, usual) => usual(),
  configured = true,
}: Options = {}) {
  const kinds = ["map_view", "entity_read", "entity_edit", "byte_diff"];
  const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
  const studio = createFakeStudio({ capabilities: capabilities as never, configured });
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) =>
      answer(name, params, () => studio.client.invokeCommand(name, params)),
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  if (configured) await waitFor(() => expect(button("Point")).toBeTruthy());
  if (atMap) await openMap();
  return { ...studio, agent: client.agent as NonNullable<StudioClient["agent"]> };
}
const button = (name: string | RegExp, within_ = chat()) =>
  within(within_).queryByRole("button", { name }) as HTMLElement;
const chat = () => screen.getByRole("main", { name: "Agent chat" });
const map = () => document.querySelector(".crt-map-viewer") as HTMLElement;
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const isDrawn = () => waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
async function openMap() {
  fireEvent.click(rail("Map"));
  await isDrawn();
}
const rest = () => act(() => new Promise((done) => setTimeout(done, 40)));
const box = () => screen.getByLabelText<HTMLTextAreaElement>("Message");
/** Types over everything, with the caret at the end or where `|` is. */
const type = (value: string) => {
  const at = value.includes("|") ? value.indexOf("|") : value.length;
  fireEvent.change(box(), { target: { value: value.replace("|", "") } });
  box().setSelectionRange(at, at);
};
const send = () => fireEvent.keyDown(box(), { key: "Enter" });
const canSend = () => waitFor(() => expect(button("Send")).toBeTruthy());
const point = () => fireEvent.click(button("Point"));
const isPointing = () => button("Point").getAttribute("aria-pressed") === "true";
function click(x: number, y: number) {
  const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
  const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
  const at = { clientX: left + (x + 0.5) * zoom * 16, clientY: top + (y + 0.5) * zoom * 16 };
  fireEvent.pointerDown(canvas(), { ...at, pointerId: 1, button: 0, buttons: 1 });
  fireEvent.pointerUp(canvas(), { ...at, pointerId: 1, button: 0, buttons: 0 });
  fireEvent.click(canvas(), { ...at, detail: 1 });
}
/** The points that the map shows, by number. */
const onMap = () =>
  within(map())
    .queryAllByRole("button", { name: /^Remove [①-⑨]/ })
    .map((each) => each.getAttribute("aria-label")?.slice("Remove ".length));
const attached = () =>
  [...(within(chat()).getAllByRole("list", { name: "Attached" }).at(-1)?.children ?? [])].map(
    (item) => item.querySelector("span")?.textContent,
  );
const HEADER = "\n\nAttached records and bytes:\n";
const MAP = "- Lower Stair [map_id=lower]";
const WARDEN =
  "People: MOSS WARDEN, 2 across, 4 down on Lower Stair [schema_id=people entity_id=lower:1]";
const THIRD =
  "People: Person 3, 8 across, 3 down on Lower Stair [schema_id=people entity_id=lower:3]";
const [ON_WARDEN, ON_GROUND] = ["① MOSS WARDEN, Lower Stair", "② 6 across, 6 down, Lower Stair"];

describe("Numbers in the message", () => {
  it("adds a number to the text at the caret and to the map", async () => {
    await start();
    type("Swap | and him");
    point();
    click(2, 4);
    expect(box().value).toBe("Swap ① and him");
    expect(onMap()).toEqual([ON_WARDEN]);
    // The caret comes after it, so you can write on.
    expect([box().selectionStart, document.activeElement]).toEqual([6, box()]);
    // A word on either side keeps its space, and what is selected gives way.
    type("put him there");
    box().setSelectionRange(8, 13);
    click(6, 6);
    expect(box().value).toBe("put him ②");
    type("near|him");
    click(6, 6);
    expect(box().value).toBe("near ③ him");
    click(5, 6);
    click(4, 6);
    expect(box().value).toBe("near ③ ④ ⑤ him");
  });

  it("removes the marker when its number is deleted from the text, and the reverse", async () => {
    await start();
    type("Swap ");
    point();
    click(2, 4);
    type("Swap ① and |");
    click(6, 6);
    expect(box().value).toBe("Swap ① and ②");
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
    type("Swap  and ②");
    expect(onMap()).toEqual([ON_GROUND]);
    // Undone or pasted back, it is the same point again.
    type("Swap ① and ②, but keep ①");
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
    // Typed twice, it goes with the last one.
    type("Swap  and ②, but keep ①");
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
    type("Swap ① and ②, but keep ①|, please");
    fireEvent.click(button(/^Remove ①/, map()));
    expect(box().value).toBe("Swap and ②, but keep, please");
    expect(box().selectionStart).toBe("Swap and ②, but keep".length);
    expect(attached()).toEqual(["② 6 across, 6 down on Lower Stair"]);
    fireEvent.click(button(/^Remove ②/));
    expect(box().value).toBe("Swap and, but keep, please");
    expect(onMap()).toEqual([]);
  });

  it("skips numbers already in the text and keeps a deleted number unused while others remain", async () => {
    await start();
    type("③ things: ");
    point();
    for (const x of [1, 3, 5]) click(x, 6);
    expect(box().value).toBe("③ things: ① ② ④");
    type("③ things: ② ④ |");
    click(7, 6);
    expect(box().value).toBe("③ things: ② ④ ⑤");
    expect(onMap()).toContain("⑤ 7 across, 6 down, Lower Stair");
    fireEvent.click(button("Clear points", map()));
    expect(box().value.trim()).toBe("③ things:");
  });

  it("leaves a typed ③ alone when there is no such point", async () => {
    const { prompts } = await start();
    type("Rule ③ says no");
    expect(onMap()).toEqual([]);
    expect(attached()).toEqual([]);
    send();
    await waitFor(() => expect(prompts).toEqual([`Rule ③ says no${HEADER}${MAP}`]));
  });

  it("changes who a number means without touching the text", async () => {
    const { prompts } = await start();
    type("Look at ");
    point();
    click(8, 3);
    click(8, 3);
    expect(box().value).toBe("Look at ①");
    send();
    await waitFor(() => expect(prompts).toEqual([`Look at ①${HEADER}${MAP}\n- ① ${THIRD}`]));
  });

  it("stops at nine and says so", async () => {
    await start();
    point();
    for (let x = 1; x < 10; x++) click(x, 6);
    expect(box().value).toBe("① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨");
    click(1, 4);
    expect(box().value).toBe("① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨");
    expect(within(map()).getAllByText(/Nine points is the most/).length).toBeGreaterThan(0);
  });

  it("draws nothing outside the chat as you type around a number", async () => {
    await start();
    point();
    click(2, 4);
    await rest();
    drawn.mockClear();
    type("Move ① one");
    type("Move ① one left");
    expect(drawn).not.toHaveBeenCalled();
  });
});

describe("What is sent", () => {
  it("points at a person by id, and at bare ground by square", async () => {
    const { prompts } = await start();
    type("Put ");
    point();
    click(2, 4);
    type("Put ① at |");
    click(6, 6);
    send();
    const lines = [
      MAP,
      `- ① ${WARDEN}`,
      "- ② 6 across, 6 down on Lower Stair [map_id=lower x=6 y=6]",
    ];
    await waitFor(() => expect(prompts).toEqual([`Put ① at ②${HEADER}${lines.join("\n")}`]));
    const shown = [...document.querySelectorAll(".crt-chat-prompt .crt-attachment")];
    expect(shown.map((each) => each.textContent)).toEqual(
      lines.map((line) => line.slice(2).replace(/ \[.*/, "")),
    );
  });

  it("sends two people as two numbered records, so a swap is exact", async () => {
    // Both have one name, and one of them is picked too.
    const { prompts } = await start({
      answer: async (name, _params, usual) => {
        const reply = (await usual()) as { look: { marks: { name: string }[] } };
        if (name !== "map_look") return reply;
        const marks = reply.look.marks.map((each) =>
          each.name === "Person 3" ? { ...each, name: "MOSS WARDEN" } : each,
        );
        return { ...reply, look: { ...reply.look, marks } };
      },
    });
    fireEvent.click(document.querySelector('[data-key="people#lower:1"]') as HTMLElement);
    await waitFor(() => expect(document.querySelector(".crt-map-picked h3")).toBeTruthy());
    type("Swap ");
    point();
    fireEvent.click(document.querySelector('[data-key="people#lower:3"]') as HTMLElement);
    type("Swap ① and |");
    click(2, 4);
    expect(onMap()).toEqual(["① MOSS WARDEN, Lower Stair", "② MOSS WARDEN, Lower Stair"]);
    send();
    const lines = [
      `- ${WARDEN}`,
      `- ① ${THIRD.replace("Person 3", "MOSS WARDEN")}`,
      `- ② ${WARDEN}`,
    ];
    await waitFor(() => expect(prompts).toEqual([`Swap ① and ②${HEADER}${lines.join("\n")}`]));
  });

  it("keeps points from two maps apart, and names both", async () => {
    const { prompts } = await start();
    type("Move ");
    point();
    click(2, 4);
    fireEvent.click(button("Point"));
    click(5, 7);
    fireEvent.click(await screen.findByRole("button", { name: "Go to Hold" }));
    await waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain("Map of Hold"));
    await isDrawn();
    point();
    type("Move ① to |");
    click(2, 1);
    expect(onMap()).toEqual([ON_WARDEN, "② 2 across, 1 down, Hold"]);
    send();
    await waitFor(() =>
      expect(prompts[0]).toBe(
        `Move ① to ②${HEADER}- Hold [map_id=hold]\n- ① ${WARDEN}\n- ② 2 across, 1 down on Hold [map_id=hold x=2 y=1]`,
      ),
    );
  });

  it("clears after sending, and keeps the points when sending fails", async () => {
    const { agent } = await start();
    const fail = vi.spyOn(agent, "sendMessage").mockRejectedValueOnce({ message: "no key" });
    type("Move ");
    point();
    click(2, 4);
    send();
    expect([onMap(), box().value, isPointing()]).toEqual([[], "", false]);
    await screen.findByRole("alert");
    expect([onMap(), box().value]).toEqual([[ON_WARDEN], "Move ①"]);
    fail.mockRestore();
    send();
    await canSend();
    expect([onMap(), box().value]).toEqual([[], ""]);
    // Nothing of it is left for the next message.
    type("Move ①");
    expect(onMap()).toEqual([]);
  });

  it("brings the points back when Stop is pressed during the check of who is picked", async () => {
    let isHeld = false;
    const { prompts } = await start({
      answer: (name, params, usual) =>
        isHeld && name === "map_look" && params.rev === undefined ? new Promise(() => {}) : usual(),
    });
    type("Move ");
    point();
    click(2, 4);
    isHeld = true;
    send();
    expect(onMap()).toEqual([]);
    fireEvent.click(button("Stop (Esc)"));
    await waitFor(() => expect(box().value).toBe("Move ①"));
    expect([onMap(), prompts]).toEqual([[ON_WARDEN], []]);
  });
});

describe("Where Point is", () => {
  it("opens the map when it is closed", async () => {
    await start({ atMap: false });
    type("Put him @|");
    fireEvent.change(box(), { target: { value: "Put him @", selectionStart: 9 } });
    const first = (await screen.findAllByRole("option"))[0];
    expect(first?.textContent).toContain("Point on the map");
    fireEvent.keyDown(box(), { key: "Enter" });
    await isDrawn();
    expect(box().value).toBe("Put him ");
    expect(isPointing()).toBe(true);
    click(6, 6);
    expect(box().value).toBe("Put him ①");
    // Point again stops.
    point();
    expect(isPointing()).toBe(false);
  });

  it("is not in the way of a record that is searched for", async () => {
    await start();
    for (const [query, isThere] of [
      ["po", true],
      ["POINT on", true],
      ["moss", false],
      ["map", false],
    ] as const) {
      fireEvent.change(box(), { target: { value: `@${query}` } });
      await rest();
      expect([query, screen.queryByText("Point on the map") !== null]).toEqual([query, isThere]);
    }
  });

  it("leads to the map and back to the message where the map covers the chat", async () => {
    window.innerWidth = 390;
    await start({ atMap: false });
    type("Put him | please");
    point();
    await isDrawn();
    click(6, 6);
    // The box is under the map, so the keyboard stays here.
    expect(document.activeElement).not.toBe(box());
    fireEvent.click(button("Back to message", map()));
    expect(document.querySelector("#ws-drawer")?.hasAttribute("inert")).toBe(true);
    expect(box().value).toBe("Put him ① please");
    expect([document.activeElement, box().selectionStart, isPointing()]).toEqual([box(), 9, false]);
    expect(attached()).toEqual(["① 6 across, 6 down on Lower Stair"]);
  });

  it("stops with Escape in the message box, before anything else", async () => {
    await start();
    point();
    click(2, 4);
    fireEvent.keyDown(box(), { key: "Escape" });
    expect(isPointing()).toBe(false);
    expect([map() !== null, box().value]).toEqual([true, "①"]);
    point();
    fireEvent.click(button("Done", map()));
    expect([isPointing(), document.activeElement]).toEqual([false, box()]);
  });

  it("keeps the map's own points when an agent is set up meanwhile, and sends none by itself", async () => {
    const { prompts, agent } = await start({ configured: false });
    expect(button("Point")).toBeNull();
    fireEvent.click(button("Point", map()));
    click(2, 4);
    click(6, 6);
    expect(box().value).toBe("");
    vi.spyOn(agent, "status").mockResolvedValue({
      ...(await agent.status()),
      configured: true,
      model: "m",
    });
    fireEvent.click(rail("Agent settings"));
    fireEvent.keyDown(await screen.findByRole("dialog"), { key: "Escape" });
    await waitFor(() => expect(button("Point")).toBeTruthy());
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
    if (!isPointing()) point();
    click(5, 6);
    expect(box().value).toBe("③");
    send();
    const line = "- ③ 5 across, 6 down on Lower Stair [map_id=lower x=5 y=6]";
    await waitFor(() => expect(prompts).toEqual([`③${HEADER}${MAP}\n${line}`]));
    await canSend();
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
    // Written into a message, it is a part of that.
    type("Look at ①");
    send();
    await waitFor(() => expect(prompts[1]).toContain(`- ① ${WARDEN}`));
    expect(onMap()).toEqual([ON_GROUND]);
    fireEvent.click(button("Clear points", map()));
    expect(onMap()).toEqual([]);
  });

  it("focuses the message box after repeated, shared-square, duplicate, tenth, and double clicks while pointing when the box is in view", async () => {
    await start();
    const clickLikeBrowser = (x: number, y: number, detail = 1) => {
      const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
      const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
      const at = { clientX: left + (x + 0.5) * zoom * 16, clientY: top + (y + 0.5) * zoom * 16 };
      fireEvent.pointerDown(canvas(), { ...at, pointerId: 1, button: 0, buttons: 1 });
      canvas().focus();
      fireEvent.pointerUp(canvas(), { ...at, pointerId: 1, button: 0, buttons: 0 });
      fireEvent.click(canvas(), { ...at, detail });
    };
    const dragLikeBrowser = (from: readonly [number, number], to: readonly [number, number]) => {
      const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
      const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
      const spot = ([x, y]: readonly [number, number]) => ({
        clientX: left + (x + 0.5) * zoom * 16,
        clientY: top + (y + 0.5) * zoom * 16,
      });
      const [a, b] = [spot(from), spot(to)];
      fireEvent.pointerDown(canvas(), { ...a, pointerId: 1, button: 0, buttons: 1 });
      canvas().focus();
      fireEvent.pointerMove(canvas(), { ...b, pointerId: 1, button: 0, buttons: 1 });
      fireEvent.pointerUp(canvas(), { ...b, pointerId: 1, button: 0, buttons: 0 });
      fireEvent.click(canvas(), { ...b, detail: 1 });
    };
    point();
    // Shared square (8, 3): first click places ①, second click switches person on ①.
    clickLikeBrowser(8, 3);
    expect(document.activeElement).toBe(box());
    clickLikeBrowser(8, 3);
    expect(document.activeElement).toBe(box());
    // Duplicate click on someone who already has a point (2, 4).
    clickLikeBrowser(2, 4);
    expect(document.activeElement).toBe(box());
    clickLikeBrowser(2, 4);
    expect(document.activeElement).toBe(box());
    // Double click on bare ground.
    clickLikeBrowser(1, 6, 1);
    clickLikeBrowser(1, 6, 2);
    fireEvent.doubleClick(canvas());
    expect(document.activeElement).toBe(box());
    // Drag to pan while pointing.
    dragLikeBrowser([5, 5], [3, 5]);
    expect(document.activeElement).toBe(box());
    // Fill up to 9 points, then make a tenth click.
    for (const x of [2, 3, 4, 5, 6, 7]) clickLikeBrowser(x, 6);
    expect(onMap()).toHaveLength(9);
    clickLikeBrowser(9, 6);
    expect(document.activeElement).toBe(box());
    // Typing "f" reaches the box, not full window.
    fireEvent.keyDown(document.activeElement as Element, { key: "f" });
    expect(document.querySelector("[data-filled]")).toBeNull();
  });

  it("decides message focus by whether the box is in view, not by wide", async () => {
    window.innerWidth = 900;
    const readSize = (side: "w" | "h") =>
      function (this: Element) {
        if (this.classList.contains("ws-panes")) return side === "w" ? 852 : 700;
        if (this.classList.contains("crt-map-body")) return side === "w" ? 400 : 600;
        if (this.classList.contains("crt-map-stage")) return side === "w" ? 400 : 300;
        return 0;
      };
    vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(readSize("w"));
    vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(readSize("h"));
    await start();
    point();
    // Narrow and not full window: drawer covers chat, so focus stays off the message box.
    canvas().focus();
    click(6, 6);
    expect(document.activeElement).not.toBe(box());
    // Enter full window at 900 px: chat floats in view even though wide is false.
    fireEvent.click(within(map()).getByRole("button", { name: "Fill the window" }));
    await waitFor(() =>
      expect(document.querySelector(".ws-panes")?.getAttribute("data-filled")).toBe("over"),
    );
    canvas().focus();
    click(5, 6);
    expect(document.activeElement).toBe(box());
  });

  it('hides "Back to message" when the message box is already in view in full window', async () => {
    window.innerWidth = 900;
    const readSize = (side: "w" | "h") =>
      function (this: Element) {
        if (this.classList.contains("ws-panes")) return side === "w" ? 852 : 700;
        if (this.classList.contains("crt-map-body")) return side === "w" ? 400 : 600;
        if (this.classList.contains("crt-map-stage")) return side === "w" ? 400 : 300;
        return 0;
      };
    vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(readSize("w"));
    vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(readSize("h"));
    await start();
    point();
    expect(button("Back to message", map())).toBeTruthy();
    fireEvent.click(within(map()).getByRole("button", { name: "Fill the window" }));
    await waitFor(() =>
      expect(document.querySelector(".ws-panes")?.getAttribute("data-filled")).toBe("over"),
    );
    expect(button("Back to message", map())).toBeNull();
    expect(button("Done", map())).toBeTruthy();
    // Done stops pointing and focuses the box without closing the map.
    fireEvent.click(button("Done", map()));
    expect([isPointing(), document.activeElement, map() !== null]).toEqual([false, box(), true]);
  });

  it("does not reuse a removed number while unused numbers remain, so undo does not remap a point", async () => {
    await start();
    type("Swap ");
    point();
    click(2, 4);
    expect(box().value).toBe("Swap ①");
    // Delete ① from text, then point somewhere else: must get ②, not ①.
    type("Swap ");
    click(6, 6);
    expect(box().value).toBe("Swap ②");
    // Undo brings ① back still meaning MOSS WARDEN, while ② is the square.
    type("Swap ① and ②");
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
  });

  it("reuses a removed number only after all nine have been used", async () => {
    await start();
    point();
    for (let x = 1; x <= 9; x++) click(x, 6);
    expect(box().value).toBe("① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨");
    fireEvent.click(button(/^Remove ③/, map()));
    expect(onMap()).toHaveLength(8);
    // All 1..9 have been used, so ③ is now reused.
    click(2, 4);
    expect(onMap().find((entry) => entry?.startsWith("③"))).toBe("③ MOSS WARDEN, Lower Stair");
  });

  it("removes point numbers through typeOver on × and Clear", async () => {
    await start();
    const commands: { cmd: string; active: Element | null; sel: string }[] = [];
    const exec = vi.fn((cmd: string, _ui?: boolean, value?: string) => {
      const input = box();
      const [start, end] = [input.selectionStart, input.selectionEnd];
      commands.push({ cmd, active: document.activeElement, sel: input.value.slice(start, end) });
      input.setRangeText(cmd === "insertText" ? (value ?? "") : "", start, end, "end");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    });
    Object.defineProperty(document, "execCommand", { configurable: true, value: exec });
    type("Swap ");
    point();
    click(2, 4);
    click(6, 6);
    click(5, 6);
    expect(box().value).toBe("Swap ① ② ③");
    commands.length = 0;
    // Remove ① via × on the map toolbar while focus is on the × button.
    const removeOne = button(/^Remove ①/, map());
    removeOne.focus();
    fireEvent.click(removeOne);
    expect(box().value).toBe("Swap ② ③");
    expect(commands).toEqual([{ cmd: "delete", active: box(), sel: " ①" }]);
    commands.length = 0;
    // Clear remaining points via Clear points on the map toolbar.
    const clearBtn = button("Clear points", map());
    clearBtn.focus();
    fireEvent.click(clearBtn);
    expect(box().value).toBe("Swap");
    expect(commands).toEqual([
      { cmd: "delete", active: box(), sel: " ②" },
      { cmd: "delete", active: box(), sel: " ③" },
    ]);
  });

  it('shows "Nine points is the most" when typed numbers take up the remaining slots', async () => {
    await start();
    type("①②③④⑤⑥⑦⑧⑨");
    point();
    expect(onMap()).toHaveLength(0);
    expect(within(map()).getAllByText(/Nine points is the most/).length).toBeGreaterThan(0);
    // Also when typed numbers combine with placed points to fill all nine.
    type("① ② ③ ④ ⑤ ");
    expect(within(map()).queryByText(/Nine points is the most/)).toBeNull();
    for (const x of [1, 2, 3, 4]) click(x, 6);
    expect(onMap()).toHaveLength(4);
    expect(within(map()).getAllByText(/Nine points is the most/).length).toBeGreaterThan(0);
  });

  it("resets point numbering to ① after Send and after loose Clear, while keeping undo safety on chat Clear", async () => {
    await start();
    point();
    click(2, 4);
    click(6, 6);
    expect(box().value).toBe("① ②");
    // Chat Clear keeps known numbers for undo safety, so the next click gets ③.
    fireEvent.click(button("Clear points", map()));
    expect(box().value).toBe("");
    click(5, 6);
    expect(box().value).toBe("③");
    // Send resets numbering back to ① for the next message.
    send();
    await canSend();
    point();
    click(4, 6);
    expect(box().value).toBe("①");
    cleanup();
    // Without a configured agent (loose mode), Clear points resets numbering back to ①.
    await start({ configured: false });
    fireEvent.click(button("Point", map()));
    click(2, 4);
    click(6, 6);
    expect(onMap()).toEqual([ON_WARDEN, ON_GROUND]);
    fireEvent.click(button("Clear points", map()));
    expect(onMap()).toEqual([]);
    click(5, 6);
    expect(onMap()).toEqual(["① 5 across, 6 down, Lower Stair"]);
  });
});

describe("Areas, keyboard pointing, freshness, lighting, and Ask about this", () => {
  function dragSquares(from: readonly [number, number], to: readonly [number, number]) {
    const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
    const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
    const spot = ([x, y]: readonly [number, number]) => ({
      clientX: left + (x + 0.5) * zoom * 16,
      clientY: top + (y + 0.5) * zoom * 16,
    });
    const [a, b] = [spot(from), spot(to)];
    fireEvent.pointerDown(canvas(), { ...a, pointerId: 1, button: 0, buttons: 1 });
    fireEvent.pointerMove(canvas(), { ...b, pointerId: 1, button: 0, buttons: 1 });
    fireEvent.pointerUp(canvas(), { ...b, pointerId: 1, button: 0, buttons: 0 });
    fireEvent.click(canvas(), { ...b, detail: 1 });
  }

  it("drags out an area, whichever way you drag", async () => {
    const { prompts } = await start();
    type("Keep ");
    point();
    // Drag down-right from (3, 4) to (8, 6).
    dragSquares([3, 4], [8, 6]);
    expect(box().value).toBe("Keep ①");
    expect(document.activeElement).toBe(box());
    expect(onMap()).toEqual(["① 3 across, 4 down to 8 across, 6 down, Lower Stair"]);
    expect(attached()).toEqual(["① 3 across, 4 down to 8 across, 6 down on Lower Stair"]);
    // Dragging up-left across the exact same corners deduplicates to the same area.
    dragSquares([8, 6], [3, 4]);
    expect(onMap()).toHaveLength(1);
    // Dragging up-left on another region normalizes corners to min..max.
    type("Keep ① and |");
    dragSquares([5, 5], [1, 2]);
    expect(box().value).toBe("Keep ① and ②");
    expect(onMap()).toEqual([
      "① 3 across, 4 down to 8 across, 6 down, Lower Stair",
      "② 1 across, 2 down to 5 across, 5 down, Lower Stair",
    ]);
    // Escape during an active area drag cancels ONLY the area drag, keeping pointing on.
    const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
    const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
    const at = (x: number, y: number) => ({
      clientX: left + (x + 0.5) * zoom * 16,
      clientY: top + (y + 0.5) * zoom * 16,
    });
    fireEvent.pointerDown(canvas(), { ...at(1, 1), pointerId: 2, button: 0, buttons: 1 });
    fireEvent.pointerMove(canvas(), { ...at(4, 3), pointerId: 2, button: 0, buttons: 1 });
    fireEvent.keyDown(canvas(), { key: "Escape" });
    fireEvent.pointerUp(canvas(), { ...at(4, 3), pointerId: 2, button: 0, buttons: 0 });
    fireEvent.click(canvas(), { ...at(4, 3), detail: 1 });
    expect(isPointing()).toBe(true);
    expect(onMap()).toHaveLength(2);
    // Second Escape exits pointing.
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(isPointing()).toBe(false);
    send();
    const lines = [
      MAP,
      "- ① 3 across, 4 down to 8 across, 6 down on Lower Stair [map_id=lower x=3 y=4 to_x=8 to_y=6]",
      "- ② 1 across, 2 down to 5 across, 5 down on Lower Stair [map_id=lower x=1 y=2 to_x=5 to_y=5]",
    ];
    await waitFor(() => expect(prompts).toEqual([`Keep ① and ②${HEADER}${lines.join("\n")}`]));
    const shown = [...document.querySelectorAll(".crt-chat-prompt .crt-attachment")];
    expect(shown.map((each) => each.textContent)).toEqual(
      lines.map((line) => line.slice(2).replace(/ \[.*/, "")),
    );
  });

  it("marks an area by keyboard", async () => {
    const { prompts } = await start();
    type("Clear ");
    point();
    canvas().focus();
    // Move cursor to (0, 0) from wherever it starts by clamping top-left, then step to (3, 4).
    for (let i = 0; i < 12; i++) fireEvent.keyDown(canvas(), { key: "ArrowLeft" });
    for (let i = 0; i < 8; i++) fireEvent.keyDown(canvas(), { key: "ArrowUp" });
    for (let i = 0; i < 3; i++) fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    for (let i = 0; i < 4; i++) fireEvent.keyDown(canvas(), { key: "ArrowDown" });
    // Stretch area with Shift + arrows, then cancel with Escape (stays in pointing).
    fireEvent.keyDown(canvas(), { key: "ArrowRight", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "ArrowDown", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(isPointing()).toBe(true);
    expect(onMap()).toEqual([]);
    // Stretch again up-left from (4, 5) to (2, 3) and commit with Enter.
    fireEvent.keyDown(canvas(), { key: "ArrowLeft", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "ArrowLeft", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "ArrowUp", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "ArrowUp", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "Enter" });
    expect(box().value).toBe("Clear ①");
    expect(onMap()).toEqual(["① 2 across, 3 down to 4 across, 5 down, Lower Stair"]);
    // Escape now exits pointing.
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect(isPointing()).toBe(false);
    send();
    await waitFor(() =>
      expect(prompts).toEqual([
        `Clear ①${HEADER}${MAP}\n- ① 2 across, 3 down to 4 across, 5 down on Lower Stair [map_id=lower x=2 y=3 to_x=4 to_y=5]`,
      ]),
    );
  });

  it("refreshes a point's name and square before sending when the person moved or was renamed", async () => {
    let renamed = false;
    const { prompts } = await start({
      answer: async (name, params, usual) => {
        const reply = (await usual()) as {
          look: { marks: { name: string; x: number; y: number }[] };
        };
        if (!renamed || name !== "map_look" || params.rev !== undefined) return reply;
        const marks = reply.look.marks.map((each) =>
          each.name === "MOSS WARDEN" ? { ...each, name: "REED CANTOR", x: 9, y: 2 } : each,
        );
        return { ...reply, look: { ...reply.look, marks } };
      },
    });
    type("Talk to ");
    point();
    click(2, 4);
    expect(box().value).toBe("Talk to ①");
    renamed = true;
    send();
    await waitFor(() =>
      expect(prompts).toEqual([
        `Talk to ①${HEADER}${MAP}\n- ① People: REED CANTOR, 9 across, 2 down on Lower Stair [schema_id=people entity_id=lower:1]`,
      ]),
    );
  });

  it("turns a point into a warning when its person or map is gone, and does not send it", async () => {
    let dropWarden = false;
    let dropHold = false;
    const { prompts } = await start({
      answer: async (name, params, usual) => {
        if (name === "map_look" && params.rev === undefined && dropHold && params.map_id === "hold")
          throw { code: "NOT_FOUND", message: "no such map" };
        const reply = (await usual()) as { look: { marks: { name: string }[] } };
        if (name !== "map_look" || params.rev !== undefined || !dropWarden) return reply;
        const marks = reply.look.marks.filter((each) => each.name !== "MOSS WARDEN");
        return { ...reply, look: { ...reply.look, marks } };
      },
    });
    type("Swap ");
    point();
    click(2, 4);
    type("Swap ① and |");
    click(6, 6);
    dropWarden = true;
    send();
    // Valid point ② still sends; gone person ① does NOT send and turns into an inline warning.
    await waitFor(() =>
      expect(prompts).toEqual([
        `Swap ① and ②${HEADER}${MAP}\n- ② 6 across, 6 down on Lower Stair [map_id=lower x=6 y=6]`,
      ]),
    );
    expect(
      await within(chat()).findByText(/① MOSS WARDEN isn't on Lower Stair any more/),
    ).toBeTruthy();
    await canSend();
    // Now test a point on another map whose map is gone.
    dropWarden = false;
    click(5, 7);
    fireEvent.click(await screen.findByRole("button", { name: "Go to Hold" }));
    await waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain("Map of Hold"));
    await isDrawn();
    point();
    type("Compare ");
    click(2, 1);
    fireEvent.click(button("Point"));
    const mapInput = screen.getByRole<HTMLInputElement>("combobox", { name: "Map" });
    mapInput.focus();
    fireEvent.input(mapInput, { target: { value: "Lower" }, inputType: "insertText" });
    fireEvent.click(await screen.findByRole("option", { name: "Lower Stair" }));
    await isDrawn();
    point();
    type("Compare ① and |");
    click(6, 6);
    dropHold = true;
    send();
    await waitFor(() =>
      expect(prompts[1]).toBe(
        `Compare ① and ②${HEADER}${MAP}\n- ② 6 across, 6 down on Lower Stair [map_id=lower x=6 y=6]`,
      ),
    );
    expect(await within(chat()).findByText(/Hold wasn't sent/)).toBeTruthy();
  });

  it("lights the marker when its number in the text or bar is pointed at, and the reverse", async () => {
    await start();
    type("Swap ");
    point();
    click(2, 4);
    type("Swap ① and |");
    click(6, 6);
    const chipOne = within(chat())
      .getByRole("button", { name: /^Remove ①/ })
      .closest("li") as HTMLElement;
    const barOne = button(/^Remove ①/, map());
    expect(chipOne.hasAttribute("data-lit")).toBe(false);
    expect(barOne.hasAttribute("data-lit")).toBe(false);
    // Pointing at marker ① on the map lights its chip in the composer and its button in the bar.
    const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
    const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
    const onWarden = { clientX: left + 2.5 * zoom * 16, clientY: top + 4.5 * zoom * 16 };
    fireEvent.pointerMove(canvas(), onWarden);
    expect(chipOne.hasAttribute("data-lit")).toBe(true);
    expect(barOne.hasAttribute("data-lit")).toBe(true);
    // Leaving the map clears the highlight.
    fireEvent.pointerLeave(canvas());
    expect(chipOne.hasAttribute("data-lit")).toBe(false);
    expect(barOne.hasAttribute("data-lit")).toBe(false);
    // Hovering chip ① in the composer lights bar ① and marker ① (verified in paint/MapPointing too).
    fireEvent.pointerEnter(chipOne);
    expect(barOne.hasAttribute("data-lit")).toBe(true);
    fireEvent.pointerLeave(chipOne);
    expect(barOne.hasAttribute("data-lit")).toBe(false);
    // Moving caret onto ① in the message text lights bar ① as well.
    box().focus();
    box().setSelectionRange(5, 5);
    fireEvent.select(box());
    expect(barOne.hasAttribute("data-lit")).toBe(true);
    // Deleting ① from the text while hovering chip ① clears stale lighting.
    fireEvent.pointerEnter(chipOne);
    fireEvent.change(box(), { target: { value: "Swap  and ②", selectionStart: 5 } });
    expect(within(chat()).queryByRole("button", { name: /^Remove ①/ })).toBeNull();
    // Bringing ① back (caret at end, away from ①) must not inherit stale lit state.
    fireEvent.change(box(), { target: { value: "Swap ① and ②", selectionStart: 12 } });
    const barReadded = button(/^Remove ①/, map());
    expect(barReadded.hasAttribute("data-lit")).toBe(false);
  });

  it("asks about someone from the menu and moves to the message box", async () => {
    const { prompts } = await start();
    const view = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
    const [left = 0, top = 0, zoom = 1] = view.match(/-?[\d.]+/g)?.map(Number) ?? [];
    const onWarden = { clientX: left + 2.5 * zoom * 16, clientY: top + 4.5 * zoom * 16 };
    // Right-click on empty ground does not open the menu.
    fireEvent.contextMenu(canvas(), {
      clientX: left + 6.5 * zoom * 16,
      clientY: top + 6.5 * zoom * 16,
    });
    expect(screen.queryByRole("menuitem", { name: "Ask about this" })).toBeNull();
    // Right-click on MOSS WARDEN opens kbui Menu with "Ask about this".
    fireEvent.contextMenu(canvas(), onWarden);
    const askItem = await screen.findByRole("menuitem", { name: "Ask about this" });
    // Let Base UI's rAF initialFocus move focus into the open menu before clicking.
    await rest();
    fireEvent.click(askItem);
    await waitFor(() =>
      expect(document.querySelector(".crt-chat-picked-words")?.textContent).toBe(
        "MOSS WARDEN · Lower Stair",
      ),
    );
    await waitFor(() => expect(document.activeElement).toBe(box()));
    // Dismissing the chip with × and choosing "Ask about this" on the same person restores the chip.
    fireEvent.click(within(chat()).getByRole("button", { name: "Leave out MOSS WARDEN" }));
    expect(document.querySelector(".crt-chat-picked-words")).toBeNull();
    fireEvent.contextMenu(canvas(), onWarden);
    const askAgain = await screen.findByRole("menuitem", { name: "Ask about this" });
    await rest();
    fireEvent.click(askAgain);
    await waitFor(() =>
      expect(document.querySelector(".crt-chat-picked-words")?.textContent).toBe(
        "MOSS WARDEN · Lower Stair",
      ),
    );
    await waitFor(() => expect(document.activeElement).toBe(box()));
    type("Check him");
    send();
    await waitFor(() => expect(prompts[0]).toContain(WARDEN));
    await canSend();
    // Make an unsaved edit on MOSS WARDEN, turn on Point, then open menu on Person 3 via menu key.
    await screen.findByRole("textbox", { name: "Across" });
    fireEvent.keyDown(canvas(), { key: "ArrowRight" });
    await screen.findByText("1 change, not saved", { selector: "output" });
    point();
    const third = mark("Person 3");
    third.focus();
    fireEvent.keyDown(third, { key: "ContextMenu" });
    const askThird = await screen.findByRole("menuitem", { name: "Ask about this" });
    await rest();
    fireEvent.click(askThird);
    // Must ask about unsaved map changes first; Keep editing preserves both pick and pointing!
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.querySelector(".crt-map-picked h3")?.textContent).toBe("MOSS WARDEN");
    expect(isPointing()).toBe(true);
    // Open again with Shift+F10 and discard edits: picks Person 3, stops pointing, and focuses box.
    third.focus();
    fireEvent.keyDown(third, { key: "F10", shiftKey: true });
    const askDiscard = await screen.findByRole("menuitem", { name: "Ask about this" });
    await rest();
    fireEvent.click(askDiscard);
    const confirmDialog = await screen.findByRole("dialog");
    fireEvent.click(within(confirmDialog).getByRole("button", { name: "Discard edits" }));
    await waitFor(() =>
      expect(document.querySelector(".crt-chat-picked-words")?.textContent).toBe(
        "Person 3 · Lower Stair",
      ),
    );
    await waitFor(() => expect(document.activeElement).toBe(box()));
    expect(isPointing()).toBe(false);
    // When built-in agent is not set up, "Ask about this" is not shown.
    cleanup();
    await start({ configured: false });
    fireEvent.contextMenu(canvas(), onWarden);
    expect(screen.queryByRole("menuitem", { name: "Ask about this" })).toBeNull();
  });
});
