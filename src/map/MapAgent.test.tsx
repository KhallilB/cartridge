// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

/** Which way each edge arrow was drawn, in degrees from the right. */
let arrows: number[] = [];

beforeEach(() => {
  arrows = [];
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  const known: Record<string | symbol, unknown> = {
    rotate: (angle: number) => arrows.push(Math.round((angle * 180) / Math.PI)),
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
const panel = () =>
  document.querySelector("#ws-drawer:not([inert], [hidden])")?.getAttribute("aria-label") ?? null;
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const onMap = (name: string) =>
  waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain(`Map of ${name},`));
const mapName = () => canvas()?.getAttribute("aria-label")?.split(",")[0];
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const note = () => document.querySelector(".crt-map-agent-note span")?.textContent ?? null;
const status = () => document.querySelector(".crt-map-viewer > output")?.textContent;
const view = () => (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
/** Close enough that the map goes on past every edge, with its left on screen. */
const lookLeft = async () => {
  for (let i = 0; i < 6; i++) fireEvent.click(button("Zoom in"));
  for (let i = 0; i < 6; i++) fireEvent.keyDown(canvas(), { key: "ArrowLeft", shiftKey: true });
  await rest();
};
const KEEPER = ["people", "lower:2"] as const;
const ON_HOLD = ["people", "hold:1"] as const;

describe("What the agent looks at", () => {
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
    await pointTo(emit, "maps", "lower", { x: 1, y: 4 });
    expect(note()).toBeNull();
    expect(status()).toBe("The agent points to a square, 1 across, 4 down.");
    await pointTo(emit, ...ON_HOLD);
    expect(mapName()).toBe("Map of Lower Stair");
    expect(note()).toBe("The agent points to Hold, another map");
  });

  it("ignores an older place that arrives late", async () => {
    const gate = hold();
    const { emit } = await startOnMap(async (_name, params, usual) => {
      const [edit] = (params.edits ?? []) as { entity_id: string }[];
      if (edit?.entity_id === "hold:1") await gate.held;
      return usual();
    });
    await pointTo(emit, ...ON_HOLD);
    await pointTo(emit, "enemies", "2");
    await gate.release();
    await rest();
    expect([note(), status()]).toEqual([null, ""]);
  });
});
