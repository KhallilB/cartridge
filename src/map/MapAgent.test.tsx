// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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

  it.each(["closed the panel", "opened another tool", "opened another map"])(
    "leaves you where you are when you %s meanwhile",
    async (what) => {
      const gate = hold();
      const { emit } = await startOnMap(async (_name, params, usual) => {
        const [edit] = (params.edits ?? []) as { entity_id: string }[];
        if (edit?.entity_id === "hold:1") await gate.held;
        return usual();
      });
      follow();
      await pointTo(emit, ...ON_HOLD);
      if (what === "closed the panel") fireEvent.click(button("Close side panel"));
      else if (what === "opened another tool") fireEvent.click(rail("Changes"));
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
    },
  );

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
    fireEvent.click(back() as HTMLElement);
    open("changes");
    expect(panel()).toBe("Changes panel");
  });

  it("pauses following when you move the map, until Back to agent or your next message", async () => {
    const { emit } = await startOnMap();
    follow();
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
    await onMap("Hold");
    // Leaving the map with the pointer still on it is no reason to come back.
    fireEvent.pointerMove(canvas(), { clientX: 200, clientY: 150 });
    await pointTo(emit, "maps", "lower");
    fireEvent.click(rail("Changes"));
    await rest();
    expect(panel()).toBe("Changes panel");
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
    const target = { project_id: FAKE_PROJECT_ID, schema_id: "rooms", entity_id: "0" };
    const edit = { expected_revision: 0, fields: { light: { kind: "u8", value: 9 } } };
    const { id } = (await client.invokeCommand("entity_propose", { ...target, ...edit })) as {
      id: string;
    };
    await act(async () => {
      await client.invokeCommand("changes_commit", {
        project_id: FAKE_PROJECT_ID,
        proposal_id: id,
      });
    });
    await gate.release();
    await waitFor(() => expect(status()).toBe("The agent points to MOSS WARDEN."));
    expect(mapName()).toBe("Map of Hold");
  });
});

/** A finished call of the agent in the chat, with the answer the runtime gives. */
async function use(studio: Awaited<ReturnType<typeof start>>, tool: string, params: Params) {
  const call = { turn_id: "t", call_id: `${tool}-${JSON.stringify(params)}`, tool };
  act(() => studio.emit("agent.tool_call", { ...call, status: "started" }));
  const { entity_type, entity_id, x, y } = params;
  const result =
    tool === "agent_focus"
      ? { kind: "agent.focus", payload: { entity_type, entity_id, summary: "", x, y } }
      : await studio.client.invokeCommand(tool, { project_id: FAKE_PROJECT_ID, ...params });
  act(() => studio.emit("agent.tool_call", { ...call, status: "completed", result }));
  await rest();
}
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
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    const link = await chat.findByRole("button", { name: "Looked at MOSS WARDEN" });
    expect(chat.getAllByRole("button", { name: /^Looked at/ })).toEqual([link]);
    fireEvent.click(link);
    await onMap("Hold");
    await waitFor(() => expect(document.activeElement).toBe(mark("MOSS WARDEN")));
    expect(pickedName()).toBeUndefined();
  });

  it("asks nothing about changes that the link leaves alone", async () => {
    const studio = await startOnMap();
    await pick("MOSS WARDEN");
    await changeSight();
    prompt(studio.emit);
    await use(studio, "entity_get", person("lower:2"));
    fireEvent.click(await screen.findByRole("button", { name: /^Looked at Keeper/ }));
    await waitFor(() => expect(document.activeElement).toBe(mark("Keeper")));
    expect([pickedName(), screen.queryByRole("dialog")]).toEqual(["MOSS WARDEN", null]);
    await screen.findByText("1 change, not saved", { selector: "output" });
    // On another map they would be lost.
    await use(studio, "entity_get", person("hold:1"));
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
    await screen.findByRole("button", { name: "Looked at Person 3" });
    expect(screen.getAllByRole("button", { name: /^Looked at/ })).toHaveLength(3);
    expect(screen.getByText("and 1 more")).toBeTruthy();
  });
});
