// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

interface Dashed {
  readonly x: number;
  readonly y: number;
  readonly by: number;
}
/** Every dashed box in the last frame, on the canvas, and how strong. */
let boxes: Dashed[] = [];
/** The same of every frame so far. */
let everBoxed = 0;

beforeEach(() => {
  [boxes, everBoxed] = [[], 0];
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  let dash: number[] = [];
  let light = false;
  const known: Record<string | symbol, unknown> = {
    globalAlpha: 1,
    clearRect: () => {
      boxes = [];
    },
    setLineDash: (next: number[]) => {
      dash = next;
    },
    set strokeStyle(colour: string) {
      light = colour === "white";
    },
    strokeRect: (x: number, y: number, w: number, h: number) => {
      // Each is stroked twice, dark and then light.
      if (dash.length === 0 || !light) return;
      boxes.push({ x: x + w / 2, y: y + h / 2, by: Number(known.globalAlpha) });
      everBoxed++;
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
type Fields = Record<string, number>;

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
  fireEvent.click(rail("Map"));
  await onMap("Lower Stair");
  await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
  const suggest = async (id: string, fields: Fields, more: Params = {}) => {
    const values = Object.entries(fields).map(([name, value]) => [name, { kind: "u8", value }]);
    const edit = { schema_id: "people", entity_id: id, fields: Object.fromEntries(values) };
    const asked = { project_id: FAKE_PROJECT_ID, expected_revision: studio.headRev(), ...more };
    let made = { id: "" };
    await act(async () => {
      made = (await client.invokeCommand("entity_propose", { ...edit, ...asked })) as typeof made;
    });
    await rest();
    return made.id;
  };
  const previews = () => studio.calls.filter(([name]) => name === "change_preview");
  return { ...studio, client, suggest, previews };
}

const rest = () => act(() => new Promise((done) => setTimeout(done, 40)));
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const onMap = (name: string) =>
  waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain(`Map of ${name},`));
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const view = () => (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
/** Where the map's corner is on the canvas, and how large a square is. */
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
/** The squares with an outline, and those that are bright. */
const outlined = () => {
  const { x, y, box } = seen();
  const square = (at: Dashed) =>
    `${Math.round((at.x - x) / box - 0.5)},${Math.round((at.y - y) / box - 0.5)}`;
  return {
    all: boxes.map(square).sort(),
    bright: boxes.filter(({ by }) => by === 1).map(square),
  };
};
const point = (x: number, y: number) => act(() => fireEvent.pointerMove(canvas(), middleOf(x, y)));
const said = () =>
  [...document.querySelectorAll(".crt-map-viewer > output")].map((el) => el.textContent).join("");

describe("What the agent suggests on the map", () => {
  it("draws every waiting suggestion on this map, and only the one pointed at is bright", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4, y: 6 });
    await suggest("lower:2", { x: 10, y: 1 });
    await suggest("hold:1", { x: 1 });
    await waitFor(() => expect(outlined()).toEqual({ all: ["10,1", "4,6"], bright: [] }));
    // Where it puts someone, and where they stand now.
    for (const [x, y, bright] of [
      [4, 6, "4,6"],
      [2, 4, "4,6"],
      [10, 1, "10,1"],
    ] as const) {
      point(x, y);
      await waitFor(() => expect(outlined().bright).toEqual([bright]));
    }
    point(6, 4);
    await waitFor(() => expect(outlined()).toEqual({ all: ["10,1", "4,6"], bright: [] }));
    act(() => mark("MOSS WARDEN").focus());
    await waitFor(() => expect(outlined().bright).toEqual(["4,6"]));
  });

  it("draws an adjusted suggestion where you put it", async () => {
    const { suggest, previews } = await start();
    await suggest("lower:1", { x: 4 });
    await waitFor(() => expect(outlined().all).toEqual(["4,4"]));
    const card = await screen.findByRole("textbox", { name: "Across" });
    const asked = (x: number) =>
      previews().filter(([, { edits }]) => JSON.stringify(edits).includes(`"value":${x}`)).length;
    fireEvent.change(card, { target: { value: "9" } });
    fireEvent.change(card, { target: { value: "7" } });
    await waitFor(() => expect(outlined().all).toEqual(["7,4"]));
    // Once for the card and once for the map, and never for the 9 on the way there.
    await waitFor(() => expect(asked(7)).toBe(2));
    expect(asked(9)).toBe(0);
    // A square that is refused leaves it where the card last could show it.
    fireEvent.change(card, { target: { value: "99" } });
    await act(() => new Promise((done) => setTimeout(done, 150)));
    expect(outlined().all).toEqual(["7,4"]);
  });

  it("removes the outline of a suggestion that is out of date or expired", async () => {
    let expires_at = 0;
    const { suggest, client } = await start(async (name, _params, usual) => {
      const found = await usual();
      if (name !== "proposal_list" || expires_at === 0) return found;
      return (found as object[]).map((p, i) => (i === 0 ? { ...p, expires_at } : p));
    });
    // Its last moments, with nothing else going on.
    const second = Math.ceil(Date.now() / 1000);
    const clock = vi.spyOn(Date, "now").mockReturnValue(second * 1000 + 600);
    expires_at = second + 1;
    await suggest("lower:1", { x: 4 });
    await suggest("lower:2", { x: 10 });
    await waitFor(() => expect(outlined().all).toEqual(["10,3", "4,4"]));
    clock.mockReturnValue(second * 1000 + 1000);
    await waitFor(() => expect(outlined().all).toEqual(["10,3"]));
    // Another change is saved, so it was made for an older version.
    const room = {
      schema_id: "rooms",
      entity_id: "0",
      fields: { light: { kind: "u8", value: 9 } },
    };
    const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, request_id: "edit-1-1" };
    await act(async () => {
      const { id } = (await client.invokeCommand("entity_propose", { ...room, ...asked })) as {
        id: string;
      };
      await client.invokeCommand("changes_commit", {
        project_id: FAKE_PROJECT_ID,
        proposal_id: id,
      });
    });
    await waitFor(() => expect(outlined().all).toEqual([]));
    await suggest("lower:3", { y: 6 });
    await waitFor(() => expect(outlined().all).toEqual(["8,6"]));
  });

  it("draws no outline for your own save", async () => {
    let save: (() => void) | undefined;
    await start(async (name, _params, usual) => {
      if (name === "changes_commit") {
        await new Promise<void>((done) => {
          save = done;
        });
      }
      return usual();
    });
    fireEvent.click(mark("MOSS WARDEN"));
    const across = await screen.findByRole("textbox", { name: "Across" });
    fireEvent.change(across, { target: { value: "4" } });
    await screen.findByText("1 change, not saved", { selector: "output" });
    fireEvent.click(await screen.findByRole("button", { name: "Save" }));
    // It waits like any suggestion until the version is made.
    await waitFor(() => expect(save).toBeTruthy());
    await rest();
    await rest();
    expect(everBoxed).toBe(0);
    save?.();
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across")).toBeTruthy());
    await waitFor(() => expect(screen.queryByText(/not saved/, { selector: "output" })).toBeNull());
    await rest();
    expect(everBoxed).toBe(0);
  });

  it("a drag carries on when a suggestion arrives", async () => {
    const { suggest } = await start();
    fireEvent.click(mark("MOSS WARDEN"));
    await screen.findByRole("textbox", { name: "Across" });
    const [from, over] = [middleOf(2, 4), middleOf(4, 4)];
    const finger = { pointerId: 1, buttons: 1 };
    fireEvent.pointerDown(canvas(), { ...finger, ...from });
    fireEvent.pointerMove(canvas(), { ...finger, ...over });
    const [camera, focus] = [view(), document.activeElement];
    await suggest("lower:2", { x: 10, y: 1 });
    await waitFor(() => expect(outlined().all).toEqual(["10,1"]));
    expect([view(), document.activeElement]).toEqual([camera, focus]);
    // On to the outline itself, which takes nothing from it.
    fireEvent.pointerMove(canvas(), { ...finger, ...middleOf(10, 1) });
    fireEvent.pointerUp(canvas(), { ...finger, ...middleOf(10, 1) });
    await screen.findByText("2 changes, not saved", { selector: "output" });
    expect(document.querySelector(".crt-map-picked h3")?.textContent).toBe("MOSS WARDEN");
  });

  it("leaves a click on an outline to whoever or whatever is under it", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 8, y: 3 });
    await suggest("lower:2", { x: 9, y: 6 });
    await waitFor(() => expect(outlined().all).toEqual(["8,3", "9,6"]));
    fireEvent.click(canvas(), middleOf(9, 6));
    await rest();
    expect(document.querySelector(".crt-map-picked h3")).toBeNull();
    fireEvent.click(canvas(), middleOf(8, 3));
    await waitFor(() =>
      expect(document.querySelector(".crt-map-picked h3")?.textContent).toBe(
        "Keeper of the Lower Lantern Stair",
      ),
    );
  });

  it("asks for each suggestion once", async () => {
    const { suggest, previews, emit } = await start();
    await suggest("lower:1", { x: 4 });
    const own = () =>
      previews().filter(([, { edits }]) => JSON.stringify(edits).includes('"value":4')).length;
    await waitFor(() => expect(outlined().all).toEqual(["4,4"]));
    // Once for the chat's card, and once for the map.
    await waitFor(() => expect(own()).toBe(2));
    await suggest("lower:2", { x: 10 });
    await waitFor(() => expect(outlined().all).toHaveLength(2));
    // Everything is read again, and none of it is new.
    act(() => emit("project.updated", {}));
    fireEvent.click(mark("Sign"));
    await rest();
    expect(own()).toBe(2);
  });

  it("outlines someone who changes without moving", async () => {
    const { suggest, client } = await start();
    await suggest("lower:2", { sight: 5 });
    await waitFor(() => expect(outlined().all).toEqual(["8,3"]));
    // What stands behind someone has no place of its own.
    const level = { level: { kind: "u8", value: 30 } };
    const enemy = { schema_id: "enemies", entity_id: "0", fields: level };
    await act(async () => {
      await client.invokeCommand("entity_propose", {
        ...enemy,
        project_id: FAKE_PROJECT_ID,
        expected_revision: 0,
      });
    });
    await waitFor(() => expect(outlined().all).toEqual(["2,4", "8,3"]));
    // One that changes nothing on this map draws nothing.
    await suggest("hold:1", { sight: 3 });
    expect(outlined().all).toEqual(["2,4", "8,3"]);
  });

  it("goes on with the others when one can't be worked out", async () => {
    const { suggest } = await start(async (name, params, usual) => {
      if (name === "change_preview" && JSON.stringify(params.edits).includes("lower:1"))
        throw { code: "CODEC", message: "damaged" };
      return usual();
    });
    await suggest("lower:1", { x: 4 });
    await suggest("lower:2", { x: 10 });
    await waitFor(() => expect(outlined().all).toEqual(["10,3"]));
    expect(document.querySelector(".crt-map-viewer")?.textContent).not.toMatch(/damaged/);
  });

  it("says it once, and on whoever it is about", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    expect(said()).toBe("");
    await waitFor(() =>
      expect(said()).toBe("The agent suggests a change to MOSS WARDEN on this map."),
    );
    await suggest("lower:2", { sight: 5 });
    await waitFor(() => expect(said()).toBe("The agent suggests changes to 2 people on this map."));
    expect(mark("MOSS WARDEN").getAttribute("aria-description")).toBe(
      "The agent suggests moving them to 4 across, 4 down",
    );
    expect(mark("Keeper").getAttribute("aria-description")).toBe(
      "The agent suggests changing them",
    );
    expect(mark("Door").hasAttribute("aria-description")).toBe(false);
  });

  it("says who would come from another map, once for the same place", async () => {
    const { suggest } = await start(async (name, params, usual) => {
      const answer = (await usual()) as { records: { after: { outcome: { place: Params } } }[] };
      // Nobody in the made-up game can change maps.
      if (name === "change_preview" && JSON.stringify(params.edits).includes("hold:1"))
        for (const { after } of answer.records)
          after.outcome.place.map = { schema_id: "maps", id: "lower" };
      return answer;
    });
    for (let i = 0; i < 2; i++) await suggest("hold:1", { x: 4, y: 5 });
    await waitFor(() =>
      expect(said()).toBe(
        "The agent suggests bringing MOSS WARDEN here, to 4 across, 5 down (2 suggestions).",
      ),
    );
  });
});
