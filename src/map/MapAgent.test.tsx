// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

/** Which way each edge arrow was drawn, in degrees from the right. */
let arrows: number[] = [];
/** Where the agent's ring was in the last frame. */
let ring: number[] | null = null;

beforeEach(() => {
  [arrows, ring] = [[], null];
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  const known: Record<string | symbol, unknown> = {
    rotate: (angle: number) => arrows.push(Math.round((angle * 180) / Math.PI)),
    clearRect: () => {
      ring = null;
    },
    ellipse: (...at: number[]) => {
      ring = at.slice(0, 2).map(Math.round);
    },
  };
  const drawing = new Proxy(known, {
    get: (kept, name) => kept[name] ?? (() => ({ addColorStop: () => {} })),
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(((kind: string) =>
    kind === "2d" ? drawing : null) as never);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;

async function start(answer: Answer = (_n, _p, usual) => usual()) {
  const capabilities = ["map_view", "entity_read", "entity_edit", "byte_diff"].map((kind) => ({
    kind,
    available: true,
    reason: null,
  }));
  const studio = createFakeStudio({ capabilities: capabilities as never });
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) =>
      answer(name, params, () => studio.client.invokeCommand(name, params)),
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  return studio;
}
async function startOnMap(answer?: Answer) {
  const studio = await start(answer);
  fireEvent.click(rail("Map"));
  await onMap("Lower Stair");
  return studio;
}
type Emit = Awaited<ReturnType<typeof start>>["emit"];

/** The agent points, and gets time to find out where that is. */
const pointTo = async (emit: Emit, entity_type: string, entity_id: string, square = {}) => {
  act(() => emit("agent.focus", { entity_type, entity_id, summary: "", ...square }));
  await rest();
};
const rest = () => act(() => new Promise((done) => setTimeout(done, 40)));
const hold = () => {
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { held, release: () => act(async () => release()) };
};
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const follow = () => fireEvent.click(button("Follow agent"));
const panel = () =>
  document.querySelector("#ws-drawer:not([inert], [hidden])")?.getAttribute("aria-label") ?? null;
const chat = () => screen.getByRole("main", { name: "Agent chat" });
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const onMap = (name: string) =>
  waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain(`Map of ${name},`));
const mapName = () => canvas()?.getAttribute("aria-label")?.split(",")[0];
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const pickedName = () => document.querySelector(".crt-map-picked h3")?.textContent;
const note = () => document.querySelector(".crt-map-agent-note span")?.textContent ?? null;
const status = () => document.querySelector(".crt-map-viewer > output")?.textContent;
const view = () => (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
const back = () => screen.queryByRole("button", { name: "Back to agent" });
async function pick(name: string) {
  fireEvent.click(await waitFor(() => mark(name)));
  await screen.findByRole("region", { name: "On the map" });
}
async function changeSight() {
  const own = within(screen.getByRole("region", { name: "On the map" }));
  const sight = await own.findByRole("textbox", { name: "Sight" });
  fireEvent.change(sight, { target: { value: "6" } });
  await screen.findByText("1 change, not saved", { selector: "output" });
  act(() => sight.blur());
}
/** Close enough that the map goes on past every edge, with its left on screen. */
const lookLeft = async () => {
  for (let i = 0; i < 6; i++) fireEvent.click(button("Zoom in"));
  for (let i = 0; i < 6; i++) fireEvent.keyDown(canvas(), { key: "ArrowLeft", shiftKey: true });
  await rest();
};
/** Counts every focus as the keyboard's, which jsdom only guesses at. */
function useKeyboard() {
  const { matches } = Element.prototype;
  vi.spyOn(Element.prototype, "matches").mockImplementation(function (this: Element, selector) {
    return matches.call(this, selector.replaceAll(":focus-visible", ":focus"));
  });
}
/** Holds the lookup of whoever is on the other map. */
const holdWarden =
  (held: Promise<void>): Answer =>
  async (_name, params, usual) => {
    const [edit] = (params.edits ?? []) as { entity_id: string }[];
    if (edit?.entity_id === "hold:1") await held;
    return usual();
  };
/** Saves a change to something that isn't on a map. */
async function commit(client: StudioClient) {
  const target = { project_id: FAKE_PROJECT_ID, schema_id: "rooms", entity_id: "0" };
  const edit = { expected_revision: 0, fields: { light: { kind: "u8", value: 9 } } };
  const { id } = (await client.invokeCommand("entity_propose", { ...target, ...edit })) as {
    id: string;
  };
  const saved = { project_id: FAKE_PROJECT_ID, proposal_id: id };
  await act(async () => void (await client.invokeCommand("changes_commit", saved)));
}
/** Reads of someone that finish at once, which fill the history. */
const readMany = (emit: Emit, count: number) =>
  act(() => {
    for (let i = 0; i < count; i++) {
      const args = { schema_id: "people", entity_id: "lower:1" };
      const result = { record: { schema_id: "people", id: "lower:1" } };
      const done = {
        turn_id: "t",
        tool: "entity_get",
        status: "completed",
        arguments: args,
        result,
      };
      emit("agent.tool_call", { ...done, call_id: `many-${i}` });
    }
  });
const KEEPER = ["people", "lower:2"] as const;
const ON_HOLD = ["people", "hold:1"] as const;

describe("What the agent looks at", () => {
  it("never changes who you picked when the agent looks at someone", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await pointTo(emit, ...KEEPER);
    expect(pickedName()).toBe("MOSS WARDEN");
    // Another map would lose the pick, so it is only named.
    await pointTo(emit, ...ON_HOLD);
    expect([pickedName(), mapName()]).toEqual(["MOSS WARDEN", "Map of Lower Stair"]);
    expect(note()).toBe("The agent points to Hold, another map");
    // Your own press may leave them.
    fireEvent.click(back() as HTMLElement);
    await onMap("Hold");
    expect(pickedName()).toBeUndefined();
  });

  it("opens the map, not Records, for a person on a map when following", async () => {
    const { emit } = await start();
    follow();
    await pointTo(emit, ...ON_HOLD);
    expect(panel()).toBe("Map panel");
    await onMap("Hold");
    expect(pickedName()).toBeUndefined();
    await pointTo(emit, "maps", "lower");
    await onMap("Lower Stair");
  });

  it("goes there when Follow agent is turned on later", async () => {
    const { emit } = await start();
    await pointTo(emit, ...ON_HOLD);
    expect(panel()).toBeNull();
    follow();
    await onMap("Hold");
  });

  it("opens Records, as today, for anything that isn't on a map", async () => {
    const { emit } = await startOnMap((name, params, usual) => {
      if (params.entity_id === "hold:1" || `${params.map_id}` === "nowhere")
        throw { code: "NOT_FOUND", message: "no such entity" };
      const [edit] = (params.edits ?? []) as { entity_id: string }[];
      if (name === "change_preview" && edit?.entity_id === "hold:1")
        throw { code: "CODEC", message: "damaged" };
      return usual();
    });
    follow();
    await pointTo(emit, "enemies", "0");
    expect(panel()).toBe("Records panel");
    expect(await screen.findByRole("heading", { name: "Moss Guard" })).toBeTruthy();
    for (const [kind, id] of [ON_HOLD, ["maps", "nowhere"]] as const) {
      fireEvent.click(rail("Map"));
      await onMap("Lower Stair");
      await pointTo(emit, kind, id);
      expect(panel()).toBe("Records panel");
    }
  });

  it("ignores an older place that arrives late", async () => {
    const gate = hold();
    const { emit } = await start(async (_name, params, usual) => {
      const [edit] = (params.edits ?? []) as { entity_id: string }[];
      if (edit?.entity_id === "hold:1") await gate.held;
      return usual();
    });
    follow();
    await pointTo(emit, ...ON_HOLD);
    await pointTo(emit, "enemies", "2");
    expect(panel()).toBe("Records panel");
    await gate.release();
    await rest();
    expect(panel()).toBe("Records panel");
    fireEvent.click(rail("Map"));
    await onMap("Lower Stair");
    expect([note(), status()]).toEqual([null, ""]);
  });

  it.each([
    "closed the panel",
    "opened another tool",
    "opened the tool it opened last",
    "opened another map",
  ])("leaves you where you are when you %s meanwhile", async (what) => {
    const gate = hold();
    const { emit } = await startOnMap(async (_name, params, usual) => {
      const [edit] = (params.edits ?? []) as { entity_id: string }[];
      if (edit?.entity_id === "hold:1") await gate.held;
      return usual();
    });
    follow();
    if (what === "opened the tool it opened last") {
      act(() => emit("ui.navigate", { pane: "changes" }));
      fireEvent.click(rail("Map"));
      await onMap("Lower Stair");
    }
    await pointTo(emit, ...ON_HOLD);
    if (what === "closed the panel") fireEvent.click(button("Close side panel"));
    else if (what.startsWith("opened another tool") || what.startsWith("opened the tool"))
      fireEvent.click(rail("Changes"));
    else {
      fireEvent.click(mark("Door"));
      fireEvent.click(await screen.findByRole("button", { name: /Hold/ }));
      await onMap("Hold");
      fireEvent.click(await waitFor(() => mark("MOSS WARDEN")));
    }
    const was = [panel(), mapName(), pickedName()];
    await gate.release();
    await rest();
    expect([panel(), mapName(), pickedName()]).toEqual(was);
  });

  it("stays with the panel the agent opened after it pointed", async () => {
    const gate = hold();
    const { emit } = await start(async (_name, params, usual) => {
      const [edit] = (params.edits ?? []) as { entity_id: string }[];
      if (edit?.entity_id === "hold:1") await gate.held;
      return usual();
    });
    follow();
    await pointTo(emit, ...ON_HOLD);
    act(() => emit("ui.navigate", { pane: "changes" }));
    expect(panel()).toBe("Changes panel");
    await gate.release();
    await rest();
    expect(panel()).toBe("Changes panel");
  });

  it("does not open or move the map with Follow agent off, and points an arrow at the edge", async () => {
    const { emit } = await start();
    await pointTo(emit, ...KEEPER);
    await pointTo(emit, "enemies", "0");
    expect(panel()).toBeNull();
    fireEvent.click(rail("Map"));
    await onMap("Lower Stair");
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    await pointTo(emit, ...KEEPER);
    // The whole map shows them already.
    expect([note(), arrows]).toEqual([null, []]);
    await lookLeft();
    const was = view();
    arrows = [];
    await pointTo(emit, ...KEEPER);
    expect(view()).toBe(was);
    expect(note()).toBe("The agent points to Keeper of the Lower Lantern Stair");
    expect(Math.abs(arrows.at(-1) ?? 180)).toBeLessThan(45);
    // Nothing follows, so there is nothing to go back to.
    expect(back()).toBeNull();
    await pointTo(emit, "maps", "lower", { x: 1, y: 4 });
    expect(note()).toBeNull();
    expect(status()).toBe("The agent points to a square, 1 across, 4 down.");
    await pointTo(emit, ...ON_HOLD);
    expect(mapName()).toBe("Map of Lower Stair");
    expect(note()).toBe("The agent points to Hold, another map");
  });

  it("does not switch maps while you have unsaved changes, drag, point or review", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await changeSight();
    for (const [kind, id] of [ON_HOLD, ["enemies", "2"]] as const) {
      await pointTo(emit, kind, id);
      expect([panel(), mapName(), pickedName()]).toEqual([
        "Map panel",
        "Map of Lower Stair",
        "MOSS WARDEN",
      ]);
    }
    follow();
    follow();
    await rest();
    expect(panel()).toBe("Map panel");
    fireEvent.click(button("Discard"));
    const [at, to] = [
      { clientX: 72, clientY: 158 },
      { clientX: 136, clientY: 158 },
    ];
    fireEvent.pointerDown(canvas(), { pointerId: 1, ...at });
    fireEvent.pointerMove(canvas(), { pointerId: 1, buttons: 1, ...to });
    const spot = () => document.querySelector(".crt-map-picked p")?.textContent;
    const was = view();
    await pointTo(emit, ...ON_HOLD);
    await pointTo(emit, "enemies", "2");
    expect([panel(), mapName(), view()]).toEqual(["Map panel", "Map of Lower Stair", was]);
    fireEvent.pointerUp(canvas(), { pointerId: 1, ...to });
    await waitFor(() => expect(spot()).toBe("4 across, 4 down"));
  });

  it("obeys the same rules when the agent opens the map panel itself", async () => {
    const { emit } = await startOnMap();
    const open = (pane: string) => act(() => emit("ui.navigate", { pane }));
    open("changes");
    expect(panel()).toBe("Map panel");
    follow();
    open("changes");
    expect(panel()).toBe("Changes panel");
    open("map");
    await onMap("Lower Stair");
    await pick("MOSS WARDEN");
    await changeSight();
    open("changes");
    expect(panel()).toBe("Map panel");
    fireEvent.click(button("Discard"));
    fireEvent.click(button("Zoom in"));
    open("changes");
    expect(panel()).toBe("Map panel");
    // What it wanted to open is where it is.
    fireEvent.click(back() as HTMLElement);
    expect(panel()).toBe("Changes panel");
    open("map");
    await onMap("Lower Stair");
  });

  it.each([1440, 900])(
    "goes back to who it names after the agent opened Changes, %i wide",
    async (width) => {
      window.innerWidth = width;
      const { emit } = await startOnMap();
      follow();
      await pointTo(emit, ...KEEPER);
      act(() => emit("ui.navigate", { pane: "changes" }));
      if (panel() !== "Map panel") fireEvent.click(rail("Map"));
      await onMap("Lower Stair");
      await lookLeft();
      expect(note()).toBe("The agent points to Keeper of the Lower Lantern Stair");
      const was = view();
      fireEvent.click(back() as HTMLElement);
      await rest();
      expect([panel(), note()]).toEqual(["Map panel", null]);
      expect(view()).not.toBe(was);
    },
  );

  it("stays with who it points to in view, whatever it wanted to open after that", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    fireEvent.click(button("Whole map"));
    await pointTo(emit, ...KEEPER);
    act(() => emit("ui.navigate", { pane: "changes" }));
    expect(note()).toBe("Following is paused");
    fireEvent.click(back() as HTMLElement);
    await rest();
    expect([panel(), note()]).toEqual(["Map panel", null]);
  });

  it.each([1440, 900])(
    "says what Back to agent opens when that isn't on the map, %i wide",
    async (width) => {
      window.innerWidth = width;
      const { emit } = await startOnMap();
      follow();
      const opens: [() => unknown, string, string][] = [
        [() => act(() => emit("ui.navigate", { pane: "changes" })), "Changes", "Changes panel"],
        [() => pointTo(emit, "enemies", "2"), "Enemies 2, in Records", "Records panel"],
        [
          () =>
            act(() =>
              emit("ui.navigate", { pane: "records", entity_type: "enemies", entity_id: "0" }),
            ),
          "Enemies 0, in Records",
          "Records panel",
        ],
      ];
      for (const [step, name, opened] of opens) {
        if (panel() !== "Map panel") fireEvent.click(rail("Map"));
        await onMap("Lower Stair");
        // It was opened, so the pause is over.
        expect(note()).toBeNull();
        fireEvent.click(button("Zoom in"));
        await step();
        expect(note()).toBe(`The agent points to ${name}`);
        expect(status()).toBe(`The agent points to ${name}.Following the agent is paused.`);
        fireEvent.click(back() as HTMLElement);
        await waitFor(() => expect(panel()).toBe(opened));
        // The keyboard goes along.
        await waitFor(() => expect(document.activeElement?.id).toBe("ws-drawer"));
      }
    },
  );

  it.each([
    ["a record", (emit: Emit) => pointTo(emit, "enemies", "2")],
    ["another panel", (emit: Emit) => act(() => emit("ui.navigate", { pane: "changes" }))],
    ["another map", (emit: Emit) => pointTo(emit, ...ON_HOLD)],
  ])("keeps the way back to %s when you keep editing", async (_what, step) => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await changeSight();
    fireEvent.click(button("Zoom in"));
    await step(emit);
    const was = note();
    expect(was).toContain("The agent points to");
    fireEvent.click(back() as HTMLElement);
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect([panel(), note(), pickedName()]).toEqual(["Map panel", was, "MOSS WARDEN"]);
    expect(status()).toContain("Following the agent is paused.");
    // Then nothing is asked twice, and it goes on.
    fireEvent.click(back() as HTMLElement);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() =>
      expect([panel(), mapName()]).not.toEqual(["Map panel", "Map of Lower Stair"]),
    );
    await pointTo(emit, ...KEEPER);
    await onMap("Lower Stair");
  });

  it("keeps your changes when Back to agent stays on this map", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await changeSight();
    await lookLeft();
    await pointTo(emit, ...KEEPER);
    fireEvent.click(back() as HTMLElement);
    await rest();
    expect(note()).toBeNull();
    expect(screen.getByText("1 change, not saved", { selector: "output" })).toBeTruthy();
  });

  it("goes on after Back to agent changed the map from the keyboard, until you use it there", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await pointTo(emit, ...ON_HOLD);
    useKeyboard();
    act(() => back()?.focus());
    fireEvent.click(back() as HTMLElement);
    await onMap("Hold");
    // Another window has the keyboard for a while.
    fireEvent.blur(document.activeElement as Element);
    await pointTo(emit, ...KEEPER);
    await onMap("Lower Stair");
    await waitFor(() => expect(mark("Door")).toBeTruthy());
    const viewer = screen.getByRole("region", { name: "Map viewer" });
    act(() => mark("Door").focus());
    // Only a place to rest, and no stop on the way for Tab.
    expect(viewer.tabIndex).toBe(-1);
    fireEvent.click(mark("Door"));
    const through = await screen.findByRole("button", { name: "Go to Hold" });
    act(() => through.focus());
    fireEvent.click(through);
    await onMap("Hold");
    await rest();
    expect(document.activeElement).toBe(viewer);
    for (const [kind, id] of [KEEPER, ["enemies", "2"]] as const) {
      await pointTo(emit, kind, id);
      expect([panel(), mapName()]).toEqual(["Map panel", "Map of Hold"]);
    }
  });

  it("keeps a place that arrives together with your message", async () => {
    const { emit } = await startOnMap();
    act(() => {
      emit("agent.prompt", { turn_id: "t", text: "Go on" });
      emit("agent.focus", { entity_type: "people", entity_id: "hold:1", summary: "" });
    });
    await rest();
    expect(note()).toBe("The agent points to Hold, another map");
  });

  it.each(["agent.prompt", "agent.chat_cleared"])(
    "forgets on %s what it wanted off the map",
    async (kind) => {
      const { emit } = await startOnMap();
      follow();
      for (const step of [
        () => emit("ui.navigate", { pane: "changes" }),
        () => emit("agent.focus", { entity_type: "enemies", entity_id: "2", summary: "" }),
      ]) {
        fireEvent.click(button("Zoom in"));
        act(step);
        await rest();
        expect(note()).not.toBeNull();
        act(() => emit(kind, { turn_id: "t", text: "Go on" }));
        fireEvent.click(button("Zoom in"));
        await rest();
        expect([note(), status()]).toEqual([null, ""]);
      }
    },
  );

  it("goes on with nothing to go to when all the agent wanted was the map", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    act(() => emit("ui.navigate", { pane: "map" }));
    expect(note()).toBe("Following is paused");
    fireEvent.click(back() as HTMLElement);
    expect([panel(), note()]).toEqual(["Map panel", null]);
    await pointTo(emit, ...ON_HOLD);
    await onMap("Hold");
  });

  it("keeps the way back to a record while you open another map", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    await pointTo(emit, "enemies", "2");
    fireEvent.click(await waitFor(() => mark("Door")));
    fireEvent.click(await screen.findByRole("button", { name: "Go to Hold" }));
    await onMap("Hold");
    expect(note()).toBe("The agent points to Enemies 2, in Records");
  });

  it("keeps the way back through a turn of any length", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    await pointTo(emit, "enemies", "2");
    readMany(emit, 210);
    expect(note()).toBe("The agent points to Enemies 2, in Records");
    fireEvent.click(back() as HTMLElement);
    expect(panel()).toBe("Records panel");
  });

  it("goes back to who it names, also when the agent asked for the map after that", async () => {
    const { emit } = await startOnMap();
    follow();
    await pointTo(emit, ...ON_HOLD);
    await onMap("Hold");
    fireEvent.click(button("Zoom in"));
    await pointTo(emit, ...KEEPER);
    act(() => emit("ui.navigate", { pane: "map" }));
    fireEvent.click(back() as HTMLElement);
    await onMap("Lower Stair");
  });

  it("ends the pause when the agent opens the map again, whichever way", async () => {
    const { emit } = await startOnMap();
    follow();
    for (const isPane of [false, true]) {
      fireEvent.click(button("Zoom in"));
      fireEvent.click(button("Close side panel"));
      if (isPane) act(() => emit("ui.navigate", { pane: "map" }));
      else await pointTo(emit, ...KEEPER);
      expect(panel()).toBe("Map panel");
      await onMap("Lower Stair");
      await pointTo(emit, ...ON_HOLD);
      await onMap("Hold");
      await pointTo(emit, "maps", "lower");
      await onMap("Lower Stair");
    }
  });

  it("follows again once Follow agent is turned off and on", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    follow();
    follow();
    await pointTo(emit, ...ON_HOLD);
    await onMap("Hold");
  });

  it.each(["agent.prompt", "agent.chat_cleared"])(
    "forgets where the agent was on %s",
    async (kind) => {
      const { emit } = await startOnMap();
      await lookLeft();
      await pointTo(emit, ...KEEPER);
      expect(note()).not.toBeNull();
      // The end of its turn leaves you time to look.
      act(() => emit("agent.message", { turn_id: "t", content: "Done", done: true }));
      expect(note()).not.toBeNull();
      arrows = [];
      act(() => emit(kind, { turn_id: "t2", text: "Go on" }));
      await rest();
      expect([note(), status(), arrows]).toEqual([null, "", []]);
      await pointTo(emit, ...ON_HOLD);
      act(() => emit(kind, { turn_id: "t3", text: "Go on" }));
      follow();
      await rest();
      expect(mapName()).toBe("Map of Lower Stair");
    },
  );

  it.each([ON_HOLD, ["enemies", "2"] as const])(
    "goes nowhere from before your message once you follow, not to %s %s",
    async (...at) => {
      const { emit } = await startOnMap();
      await pointTo(emit, ...at);
      prompt(emit);
      follow();
      await rest();
      expect(panel()).toBe("Map panel");
      await onMap("Lower Stair");
    },
  );

  it("drops a place that is still being looked up when your next message starts", async () => {
    const gate = hold();
    const { emit } = await startOnMap(holdWarden(gate.held));
    await pointTo(emit, ...ON_HOLD);
    act(() => emit("agent.prompt", { turn_id: "t", text: "Go on" }));
    await gate.release();
    await rest();
    expect([note(), status()]).toEqual([null, ""]);
  });

  it("says that following is paused only once there is something to go back to", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    await rest();
    expect([note(), back(), status()]).toEqual([null, null, ""]);
    await pointTo(emit, "enemies", "2");
    expect(note()).toBe("The agent points to Enemies 2, in Records");
    act(() => emit("agent.prompt", { turn_id: "t", text: "Go on" }));
    fireEvent.click(button("Zoom in"));
    await rest();
    expect(note()).toBeNull();
  });

  it("really follows after Back to agent from the keyboard, and never drops the focus", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    fireEvent.click(button("Zoom in"));
    await pointTo(emit, ...KEEPER);
    useKeyboard();
    act(() => back()?.focus());
    fireEvent.click(back() as HTMLElement);
    await rest();
    const viewer = screen.getByRole("region", { name: "Map viewer" });
    expect(document.activeElement).toBe(viewer);
    await pointTo(emit, "enemies", "2");
    expect(panel()).toBe("Records panel");
    await waitFor(() => expect(document.activeElement?.id).toBe("ws-drawer"));
    await pointTo(emit, "maps", "lower");
    await onMap("Lower Stair");
    // The keys of the map are in use again.
    await waitFor(() => expect(mark("Keeper")).toBeTruthy());
    act(() => mark("Keeper").focus());
    await pointTo(emit, "enemies", "0");
    expect(panel()).toBe("Map panel");
  });

  it("asks before Back to agent loses changes on another map", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await changeSight();
    await pointTo(emit, ...ON_HOLD);
    fireEvent.click(back() as HTMLElement);
    const question = within(await screen.findByRole("dialog"));
    expect([mapName(), pickedName()]).toEqual(["Map of Lower Stair", "MOSS WARDEN"]);
    fireEvent.click(question.getByRole("button", { name: "Discard edits" }));
    await onMap("Hold");
    await waitFor(() => expect(document.activeElement).not.toBe(document.body));
  });

  it("goes nowhere old while the next place is looked up", async () => {
    const gate = hold();
    const { emit } = await start(holdWarden(gate.held));
    await pointTo(emit, "maps", "lower");
    await pointTo(emit, ...ON_HOLD);
    follow();
    await rest();
    expect(panel()).toBeNull();
    await gate.release();
    await onMap("Hold");
  });

  it("reads nothing to find someone on the open map, unless that is of an older version", async () => {
    const gate = hold();
    let isHeld = false;
    const looked = vi.fn();
    const { emit, client } = await startOnMap(async (name, params, usual) => {
      // The map reads others for itself.
      if (name === "change_preview" && JSON.stringify(params).includes(KEEPER[1])) looked();
      if (name === "map_look" && isHeld) await gate.held;
      return usual();
    });
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    await pointTo(emit, ...KEEPER);
    expect(looked).not.toHaveBeenCalled();
    isHeld = true;
    await commit(client);
    await pointTo(emit, ...KEEPER);
    expect(looked).toHaveBeenCalled();
    await gate.release();
  });

  it("asks nothing about an open record when Follow agent goes to the map", async () => {
    const { emit } = await start();
    follow();
    await pointTo(emit, "enemies", "2");
    follow();
    const level = await screen.findByRole("textbox", { name: "Level" });
    fireEvent.change(level, { target: { value: "12" } });
    await screen.findByText("1 change, not saved", { selector: "output" });
    act(() => level.blur());
    await pointTo(emit, ...ON_HOLD);
    follow();
    await rest();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button("Follow agent").getAttribute("aria-pressed")).toBe("true");
  });

  it.each(["Close side panel", "Changes"])(
    "follows on a map that %s took from under the pointer",
    async (name) => {
      const { emit } = await startOnMap();
      follow();
      fireEvent.pointerMove(canvas(), { clientX: 200, clientY: 150 });
      fireEvent.click(name === "Changes" ? rail(name) : button(name));
      await pointTo(emit, ...KEEPER);
      await onMap("Lower Stair");
      await pointTo(emit, ...ON_HOLD);
      await onMap("Hold");
    },
  );

  it("shows the map alone for a square that isn't on it, and says nothing of the square", async () => {
    const { emit } = await start((name, params, usual) => {
      if (name === "map_look" && Number(params.x ?? 0) > 10)
        throw { code: "INVALID_PARAMS", message: "That window reaches outside the map" };
      return usual();
    });
    follow();
    for (const [kind, id] of [["maps", "hold"], KEEPER] as const) {
      await pointTo(emit, kind, id, { x: 300, y: 2 });
      await onMap(id === "hold" ? "Hold" : "Lower Stair");
      await waitFor(() => expect(document.querySelector(".crt-map-mark")).toBeTruthy());
      expect([panel(), note(), status()]).toEqual(["Map panel", null, ""]);
    }
  });

  it("pauses following when you move the map, until Back to agent or your next message", async () => {
    const { emit } = await startOnMap();
    follow();
    await pointTo(emit, "maps", "lower");
    await lookLeft();
    expect(note()).toBe("Following is paused");
    const was = view();
    await pointTo(emit, ...KEEPER);
    await pointTo(emit, ...ON_HOLD);
    expect([mapName(), view()]).toEqual(["Map of Lower Stair", was]);
    await pointTo(emit, ...KEEPER);
    fireEvent.click(back() as HTMLElement);
    await rest();
    expect(view()).not.toBe(was);
    expect([note(), back()]).toEqual([null, null]);

    fireEvent.wheel(canvas(), { deltaX: -300 });
    await rest();
    expect(back()?.getAttribute("aria-description")).toContain("follows it again");
    act(() => emit("agent.prompt", { turn_id: "t", text: "Go on" }));
    await pointTo(emit, ...ON_HOLD);
    await onMap("Hold");
  });

  it("goes back to a record with Back to agent, and asks about changes", async () => {
    const { emit } = await startOnMap();
    follow();
    await pick("MOSS WARDEN");
    await changeSight();
    await pointTo(emit, "enemies", "2");
    fireEvent.click(button("Zoom in"));
    fireEvent.click(back() as HTMLElement);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("heading", { name: "Clay Knight" })).toBeTruthy();
    expect(panel()).toBe("Records panel");
  });

  it("moves nothing under a pointer, and goes there once it is gone", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.pointerMove(canvas(), { clientX: 200, clientY: 150 });
    await pointTo(emit, ...ON_HOLD);
    expect(mapName()).toBe("Map of Lower Stair");
    expect(note()).toBe("The agent points to Hold, another map");
    fireEvent.pointerLeave(canvas());
    fireEvent.pointerOver(chat());
    await onMap("Hold");
    // Leaving the map with the pointer still on it is no reason to come back.
    fireEvent.pointerMove(canvas(), { clientX: 200, clientY: 150 });
    await pointTo(emit, "maps", "lower");
    fireEvent.click(rail("Changes"));
    await rest();
    expect(panel()).toBe("Changes panel");
  });

  describe("with the pointer on the map", () => {
    const open = (emit: Emit, pane: string) => act(() => emit("ui.navigate", { pane }));
    async function pointed(answer?: Answer) {
      const studio = await startOnMap(answer);
      follow();
      fireEvent.pointerMove(canvas(), { clientX: 200, clientY: 150 });
      return studio.emit;
    }
    const leave = async () => {
      fireEvent.pointerLeave(canvas());
      fireEvent.pointerOver(chat());
      await rest();
    };
    const row = () =>
      document.querySelector('.crt-map-event-item[data-key="people#lower:2"]') as HTMLElement;
    /** From the map to something else in the panel, before it is pressed. */
    const reach = async (to: Element) => {
      fireEvent.pointerLeave(canvas(), { relatedTarget: to });
      fireEvent.pointerOver(to);
      await rest();
    };
    const touch = { pointerType: "touch", pointerId: 5 };
    const lift = (at: Element, stay: readonly object[] = []) => {
      fireEvent.pointerUp(at, touch);
      fireEvent.pointerOut(at, { ...touch, relatedTarget: null });
      fireEvent.pointerLeave(at, { ...touch, relatedTarget: null });
      // jsdom leaves the fingers out of its own touch events.
      const fingers = { touches: stay, targetTouches: stay };
      fireEvent(at, Object.assign(new Event("touchend", { bubbles: true }), fingers));
    };
    /** From here on time only passes when told, so a slow machine changes nothing. */
    const holdTime = () => {
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      onTestFinished(() => void vi.useRealTimers());
    };
    const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
    const RECORD = (emit: Emit) => pointTo(emit, "enemies", "2");
    const PANE = async (emit: Emit) => open(emit, "changes");

    it.each<[string, string, (emit: Emit) => unknown]>([
      ["a record", "Records panel", (emit) => pointTo(emit, "enemies", "2")],
      ["a pane", "Changes panel", (emit) => open(emit, "changes")],
      [
        "a pane while the place it named before is looked up",
        "Changes panel",
        async (emit) => {
          act(() =>
            emit("agent.focus", { entity_type: "people", entity_id: "hold:1", summary: "" }),
          );
          open(emit, "changes");
          await rest();
        },
      ],
      [
        "a record after a pane",
        "Records panel",
        async (emit) => {
          open(emit, "changes");
          await pointTo(emit, "enemies", "2");
        },
      ],
    ])("opens %s only once it has left", async (_what, opened, step) => {
      const emit = await pointed();
      await step(emit);
      await rest();
      expect([panel(), mapName()]).toEqual(["Map panel", "Map of Lower Stair"]);
      await leave();
      expect(panel()).toBe(opened);
    });

    it.each<[string, (emit: Emit) => unknown]>([
      ["your next message", (emit) => prompt(emit)],
      ["Follow agent going off and on", () => [follow(), follow()]],
      ["you moving the map", () => fireEvent.click(button("Zoom in"))],
    ])("opens no pane from before %s", async (_what, step) => {
      const emit = await pointed();
      open(emit, "changes");
      step(emit);
      await rest();
      await leave();
      expect(panel()).toBe("Map panel");
    });

    it.each<[string, string, (emit: Emit) => Promise<void>]>([
      ["a record", "Records panel", RECORD],
      ["a pane", "Changes panel", PANE],
    ])(
      "keeps %s waiting while you reach for anything in the panel",
      async (_what, opened, step) => {
        const emit = await pointed();
        await pick("MOSS WARDEN");
        await step(emit);
        await reach(button("Zoom in"));
        const editor = within(screen.getByRole("region", { name: "On the map" }));
        await reach(await editor.findByRole("textbox", { name: "Sight" }));
        await reach(button("Close side panel"));
        expect([panel(), pickedName()]).toEqual(["Map panel", "MOSS WARDEN"]);
        fireEvent.click(button("‹ On this map"));
        await reach(await waitFor(row));
        expect(panel()).toBe("Map panel");
        await leave();
        expect(panel()).toBe(opened);
      },
    );

    it("keeps another map waiting there too, but not a move of this one", async () => {
      const emit = await pointed();
      await pointTo(emit, ...ON_HOLD);
      await reach(row());
      expect(mapName()).toBe("Map of Lower Stair");
      await leave();
      await onMap("Hold");
      await pointTo(emit, "maps", "lower");
      await onMap("Lower Stair");
      await lookLeft();
      // Following goes on where the map is.
      follow();
      follow();
      fireEvent.pointerMove(canvas(), { clientX: 200, clientY: 150 });
      const was = view();
      await pointTo(emit, ...KEEPER);
      expect(view()).toBe(was);
      await reach(button("Zoom in"));
      expect(view()).not.toBe(was);
    });

    it("holds nothing for good when the pointer leaves the window", async () => {
      const emit = await pointed();
      await RECORD(emit);
      fireEvent.pointerOut(canvas(), { pointerType: "mouse", relatedTarget: button("Zoom in") });
      await rest();
      expect(panel()).toBe("Map panel");
      fireEvent.pointerOut(canvas(), { pointerType: "mouse", relatedTarget: null });
      await rest();
      expect(panel()).toBe("Records panel");
    });

    it("holds nothing for good when the panel closes under the pointer", async () => {
      const emit = await pointed();
      await RECORD(emit);
      fireEvent.pointerOver(button("Close side panel"));
      fireEvent.click(button("Close side panel"));
      await rest();
      expect(panel()).toBeNull();
      await PANE(emit);
      expect(panel()).toBe("Changes panel");
    });

    it.each(["canvas", "list"])(
      "waits for a finger that rests on the %s, and for its tap",
      async (on) => {
        const { emit } = await startOnMap();
        follow();
        const at = on === "canvas" ? canvas() : await waitFor(row);
        fireEvent.pointerDown(at, touch);
        await RECORD(emit);
        expect(panel()).toBe("Map panel");
        holdTime();
        lift(at);
        await pass(300);
        // The click of a tap comes after the finger is gone.
        expect(panel()).toBe("Map panel");
        await pass(100);
        expect(panel()).toBe("Records panel");
      },
    );

    it("goes on waiting for a mouse that has clicked, as it is still there", async () => {
      const emit = await pointed();
      await RECORD(emit);
      const mouse = { pointerType: "mouse", pointerId: 1 };
      holdTime();
      fireEvent.pointerDown(button("Zoom in"), mouse);
      fireEvent.pointerUp(button("Zoom in"), mouse);
      await pass(450);
      expect(panel()).toBe("Map panel");
    });

    it("goes on waiting for a finger that comes down again right after a tap", async () => {
      const { emit } = await startOnMap();
      follow();
      const at = await waitFor(row);
      fireEvent.pointerDown(at, touch);
      await RECORD(emit);
      holdTime();
      lift(at);
      fireEvent.pointerDown(at, touch);
      await pass(450);
      expect(panel()).toBe("Map panel");
    });

    it("moves this map once a finger that rested on it is gone", async () => {
      const { emit } = await startOnMap();
      await lookLeft();
      follow();
      fireEvent.pointerDown(canvas(), touch);
      const was = view();
      await pointTo(emit, ...KEEPER);
      expect(view()).toBe(was);
      lift(canvas());
      await waitFor(() => expect(view()).not.toBe(was));
    });

    it("leaves this map under a finger that stays when another lifts", async () => {
      const { emit } = await startOnMap();
      await lookLeft();
      follow();
      const other = { pointerId: 6, clientX: 200, clientY: 150 };
      fireEvent.pointerDown(canvas(), touch);
      fireEvent.pointerDown(canvas(), { ...touch, ...other });
      const was = view();
      lift(canvas(), [other]);
      await pointTo(emit, ...KEEPER);
      expect(view()).toBe(was);
      lift(canvas());
      await waitFor(() => expect(view()).not.toBe(was));
    });

    it("waits while a finger scrolls the panel, which cancels its pointer", async () => {
      const { emit } = await startOnMap();
      follow();
      const at = await waitFor(row);
      fireEvent.pointerDown(at, touch);
      await PANE(emit);
      holdTime();
      fireEvent.pointerCancel(at, touch);
      await pass(1000);
      expect(panel()).toBe("Map panel");
      lift(at);
      await pass(400);
      expect(panel()).toBe("Changes panel");
    });

    it("leaves you where you went meanwhile", async () => {
      const emit = await pointed();
      open(emit, "changes");
      fireEvent.click(rail("Bytes"));
      await rest();
      expect(panel()).not.toBe("Changes panel");
    });
  });

  it("goes back to the newer record when one was asked for in Records after another", async () => {
    const { emit } = await startOnMap();
    follow();
    fireEvent.click(button("Zoom in"));
    await pointTo(emit, "enemies", "2");
    act(() => emit("ui.navigate", { pane: "records", entity_type: "enemies", entity_id: "0" }));
    expect(note()).toBe("The agent points to Enemies 0, in Records");
    fireEvent.click(back() as HTMLElement);
    expect(await screen.findByRole("heading", { name: "Moss Guard" })).toBeTruthy();
  });

  it("remembers a pane that was asked for while Follow agent was off", async () => {
    const { emit } = await startOnMap();
    act(() => emit("ui.navigate", { pane: "changes" }));
    follow();
    expect(panel()).toBe("Map panel");
    fireEvent.click(button("Zoom in"));
    expect(note()).toBe("The agent points to Changes");
  });

  it("stays out of the way in a narrow window, but moves a map that is open", async () => {
    const { emit } = await start();
    follow();
    window.innerWidth = 900;
    act(() => void window.dispatchEvent(new Event("resize")));
    await pointTo(emit, ...ON_HOLD);
    expect(panel()).toBeNull();
    fireEvent.click(rail("Map"));
    await onMap("Lower Stair");
    act(() => (document.activeElement as HTMLElement).blur());
    await pointTo(emit, ...ON_HOLD);
    await onMap("Hold");
  });

  it("goes to someone on a map that is still being read, also in a newer version", async () => {
    const gate = hold();
    const { emit, client } = await startOnMap(async (name, params, usual) => {
      if (name === "map_look" && params.map_id === "hold") await gate.held;
      return usual();
    });
    follow();
    await pointTo(emit, ...ON_HOLD);
    await onMap("Hold");
    expect(status()).toBe("");
    await commit(client);
    await gate.release();
    await waitFor(() => expect(status()).toBe("The agent points to MOSS WARDEN."));
    expect(mapName()).toBe("Map of Hold");
  });
});

/** A finished call of the agent in the chat, with the answer the runtime gives. */
async function use(
  studio: Awaited<ReturnType<typeof start>>,
  tool: string,
  params: Params,
  turn_id = "t",
) {
  const call = { turn_id, call_id: `${tool}-${JSON.stringify(params)}`, tool };
  act(() => studio.emit("agent.tool_call", { ...call, status: "started" }));
  const { entity_type, entity_id, x, y } = params;
  const result =
    tool === "agent_focus"
      ? { kind: "agent.focus", payload: { entity_type, entity_id, summary: "", x, y } }
      : await studio.client.invokeCommand(tool, { project_id: FAKE_PROJECT_ID, ...params });
  act(() => studio.emit("agent.tool_call", { ...call, status: "completed", result }));
  await rest();
}
const finish = (emit: Emit) =>
  act(() => emit("agent.message", { turn_id: "t", content: "Done", done: true }));
const links = () => screen.queryAllByRole("button", { name: /^Looked at/ });
const prompt = (emit: Emit) =>
  act(() => emit("agent.prompt", { turn_id: "t", text: "Who is here?" }));

describe("What the agent read", () => {
  // The map is at 2x in the middle of 400 by 300, so its corner is at 8 across and 22 down.
  const middle = (x: number, y: number) => [8 + (x + 0.5) * 32, 22 + (y + 0.5) * 32];
  const person = (id: string) => ({ schema_id: "people", entity_id: id });

  it("rings what the agent last read, and removes it when the turn ends", async () => {
    const studio = await startOnMap();
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    const { emit } = studio;
    const ends = [
      ["agent.message", { turn_id: "t", content: "Done", done: true }],
      ["agent.error", { turn_id: "t", code: "PROVIDER", message: "It is gone" }],
      ["agent.error", { turn_id: "t", code: "TURN_CANCELLED", message: "Stopped" }],
      ["agent.chat_cleared", {}],
    ] as const;
    for (const [kind, payload] of ends) {
      prompt(emit);
      const asked = { turn_id: "t", call_id: "c", tool: "entity_get", status: "started" };
      act(() => emit("agent.tool_call", asked));
      await rest();
      expect(ring).toBeNull();
      await use(studio, "entity_get", person("lower:1"));
      expect(ring).toEqual(middle(2, 4));
      // Neither a fight nor someone on another map is on this one.
      await use(studio, "entity_get", { schema_id: "enemies", entity_id: "0" });
      await use(studio, "entity_get", person("hold:1"));
      expect(ring).toEqual(middle(2, 4));
      await use(studio, "agent_focus", { entity_type: "maps", entity_id: "lower", x: 5, y: 6 });
      expect(ring).toEqual(middle(5, 6));
      const [schema_id, entity_ids] = ["people", ["lower:1", "lower:2"]];
      await use(studio, "entity_get_batch", { schema_id, entity_ids });
      expect(ring?.[0]).toBe(middle(8, 3)[0]);
      act(() => emit(kind, payload));
      await rest();
      expect(ring).toBeNull();
    }
    expect(pickedName()).toBeUndefined();
  });

  it("says who the agent looked at, as a link to the map", async () => {
    const studio = await start();
    prompt(studio.emit);
    await use(studio, "entity_get", { schema_id: "enemies", entity_id: "0" });
    await use(studio, "entity_get", person("hold:1"));
    // The chat is read out as it grows, so they come together at the end.
    expect(links()).toEqual([]);
    finish(studio.emit);
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    const link = await chat.findByRole("button", { name: "Looked at MOSS WARDEN" });
    expect(chat.getAllByRole("button", { name: /^Looked at/ })).toEqual([link]);
    fireEvent.click(link);
    await onMap("Hold");
    await waitFor(() => expect(document.activeElement).toBe(mark("MOSS WARDEN")));
    expect(pickedName()).toBeUndefined();
    // Only once: a new version doesn't take the keyboard back.
    act(() => canvas().focus());
    await commit(studio.client);
    await rest();
    expect(document.activeElement).toBe(canvas());
  });

  it("asks nothing about changes that the link leaves alone", async () => {
    const studio = await startOnMap();
    await pick("MOSS WARDEN");
    await changeSight();
    prompt(studio.emit);
    await use(studio, "entity_get", person("lower:2"));
    finish(studio.emit);
    fireEvent.click(await screen.findByRole("button", { name: /^Looked at Keeper/ }));
    await waitFor(() => expect(document.activeElement).toBe(mark("Keeper")));
    expect([pickedName(), screen.queryByRole("dialog")]).toEqual(["MOSS WARDEN", null]);
    await screen.findByText("1 change, not saved", { selector: "output" });
    // On another map they would be lost.
    prompt(studio.emit);
    await use(studio, "entity_get", person("hold:1"));
    finish(studio.emit);
    fireEvent.click(await screen.findByRole("button", { name: "Looked at MOSS WARDEN" }));
    const question = within(await screen.findByRole("dialog"));
    expect(mapName()).toBe("Map of Lower Stair");
    fireEvent.click(question.getByRole("button", { name: "Discard edits" }));
    await onMap("Hold");
  });

  it("lists only the last few, and says how many more there are", async () => {
    const studio = await start();
    prompt(studio.emit);
    const entity_ids = ["lower:1", "hold:1", "lower:2", "lower:3"];
    await use(studio, "entity_get_batch", { schema_id: "people", entity_ids });
    finish(studio.emit);
    await screen.findByRole("button", { name: "Looked at Person 3" });
    expect(screen.getAllByRole("button", { name: /^Looked at/ })).toHaveLength(3);
    expect(screen.getByText("and 1 more")).toBeTruthy();
  });

  it("keeps the other links when one record can't be read, and asks few times", async () => {
    const asked: string[][] = [];
    const studio = await start((name, params, usual) => {
      if (name !== "change_preview") return usual();
      const ids = (params.edits as { schema_id: string; entity_id: string }[]).map(
        ({ schema_id, entity_id }) => `${schema_id}#${entity_id}`,
      );
      asked.push(ids);
      if (ids.includes("people#nobody"))
        throw { code: "INVALID_PARAMS", message: "There is no record nobody in People" };
      return usual();
    });
    prompt(studio.emit);
    for (const id of ["lower:1", "lower:2", "hold:1", "lower:3"])
      await use(studio, "entity_get", person(id));
    // Pointing isn't checked, and a map would send all its squares.
    await use(studio, "agent_focus", { entity_type: "people", entity_id: "nobody" });
    await use(studio, "agent_focus", { entity_type: "maps", entity_id: "lower", x: 1, y: 1 });
    expect(asked).toEqual([]);
    finish(studio.emit);
    await waitFor(() => expect(links()).toHaveLength(3));
    expect(screen.getByText("and 1 more")).toBeTruthy();
    expect(asked[0]).toHaveLength(5);
    expect(asked.length).toBeLessThan(8);
    expect(asked.flat().filter((key) => key.startsWith("maps"))).toEqual([]);
    // The answers of this version are kept, also for the next message.
    const before = asked.length;
    prompt(studio.emit);
    await use(studio, "entity_get", person("lower:2"));
    finish(studio.emit);
    await waitFor(() => expect(links()).toHaveLength(4));
    expect(asked).toHaveLength(before);
  });

  it("still waits for the end of a turn that is longer than the history", async () => {
    const asks = vi.fn();
    const studio = await start((name, _params, usual) => {
      if (name === "change_preview") asks();
      return usual();
    });
    prompt(studio.emit);
    readMany(studio.emit, 210);
    await use(studio, "entity_get", person("lower:2"));
    expect([asks.mock.calls.length, links().length]).toEqual([0, 0]);
    finish(studio.emit);
    await waitFor(() => expect(links()).toHaveLength(2));
    expect(asks).toHaveBeenCalledTimes(1);
  });

  it.each<[string, (emit: Emit) => void]>([
    ["the turn is over", (emit) => finish(emit)],
    ["the chat is cleared", (emit) => act(() => emit("agent.chat_cleared", {}))],
  ])("waits for nothing when an agent reads after %s", async (_what, end) => {
    const studio = await start();
    prompt(studio.emit);
    end(studio.emit);
    await use(studio, "entity_get", person("lower:2"), "outside");
    await waitFor(() => expect(links()).toHaveLength(1));
  });

  it("shows no link while no read works, and doesn't keep asking", async () => {
    const asks = vi.fn();
    let isGone = true;
    const studio = await start((name, _params, usual) => {
      if (name !== "change_preview" || !isGone) return usual();
      asks();
      throw { code: "INTERNAL", message: "gone" };
    });
    prompt(studio.emit);
    for (const id of ["lower:1", "lower:2", "lower:3"]) await use(studio, "entity_get", person(id));
    finish(studio.emit);
    await rest();
    expect(asks).toHaveBeenCalledTimes(1);
    expect(links()).toEqual([]);
    isGone = false;
    prompt(studio.emit);
    await use(studio, "entity_get", person("lower:1"));
    finish(studio.emit);
    await waitFor(() => expect(links()).toHaveLength(1));
  });
});
