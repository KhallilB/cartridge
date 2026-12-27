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
    expect(box().value).toBe("put him ①");
    type("near|him");
    click(6, 6);
    expect(box().value).toBe("near ① him");
    click(5, 6);
    click(4, 6);
    expect(box().value).toBe("near ① ② ③ him");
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

  it("gives a number that was deleted to the next one, and never one that is in the text", async () => {
    await start();
    type("③ things: ");
    point();
    for (const x of [1, 3, 5]) click(x, 6);
    expect(box().value).toBe("③ things: ① ② ④");
    type("③ things: ② ④ |");
    click(7, 6);
    expect(onMap()[0]).toBe("① 7 across, 6 down, Lower Stair");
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
});
