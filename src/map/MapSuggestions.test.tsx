// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { pointedAt } from "../approvals/pointedAt";
import type { StudioClient } from "../ipc/client";
import type { PreviewRecord } from "../outcome/model";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

interface Dashed {
  readonly x: number;
  readonly y: number;
  readonly by: number;
  readonly width: number;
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
      boxes.push({
        x: x + w / 2,
        y: y + h / 2,
        by: Number(known.globalAlpha),
        width: Number(known.lineWidth),
      });
      everBoxed++;
    },
  };
  const drawing = new Proxy(known, {
    get: (kept, name) => kept[name] ?? (() => ({ addColorStop: () => {} })),
  });
  // The small pictures in the chat are drawn too, and are no part of the map.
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

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;
type Fields = Record<string, number>;

async function start(answer: Answer = (_n, _p, usual) => usual(), atMap = true) {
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
  if (atMap) {
    fireEvent.click(rail("Map"));
    await onMap("Lower Stair");
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
  }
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
  const own = async (name: string, proposal_id: string) => {
    const project_id = FAKE_PROJECT_ID;
    await act(async () => {
      await studio.client.invokeCommand(name, { project_id, proposal_id, reason: "No" });
    });
    await rest();
  };
  const previews = () => studio.calls.filter(([name]) => name === "change_preview");
  return { ...studio, client, suggest, own, previews };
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
const square = (at: Dashed) => {
  const { x, y, box } = seen();
  return `${Math.round((at.x - x) / box - 0.5)},${Math.round((at.y - y) / box - 0.5)}`;
};
const outlined = () => {
  return {
    all: boxes.map(square).sort(),
    bright: boxes.filter(({ by }) => by === 1).map(square),
  };
};
/** Those that stand out among the bright ones. */
const wide = () => boxes.filter(({ width }) => width > 3).map(square);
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
    // Once for the card and the map together, and never for the 9 on the way there.
    await waitFor(() => expect(asked(7)).toBe(1));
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
    // Once for the chat's card and the map together.
    expect(own()).toBe(1);
    await suggest("lower:2", { x: 10 });
    await waitFor(() => expect(outlined().all).toHaveLength(2));
    // Everything is read again, and none of it is new.
    act(() => emit("project.updated", {}));
    fireEvent.click(mark("Sign"));
    await rest();
    expect(own()).toBe(1);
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

describe("Pointing at a suggestion's card", () => {
  const cardOf = async (name: RegExp) =>
    within(screen.getByRole("main", { name: "Agent chat" })).findByRole("group", { name });
  const isLit = (el: Element) => el.hasAttribute("data-lit");

  it("lights the person when the card is pointed at, and the reverse", async () => {
    const { client } = await start();
    await act(async () => {
      const edits = ["lower:1", "lower:2"].map((entity_id, i) => ({
        ...{ schema_id: "people", entity_id },
        fields: { x: { kind: "u8", value: 4 + 6 * i } },
      }));
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, edits };
      await client.invokeCommand("entity_batch_propose", asked);
    });
    await waitFor(() => expect(outlined().all).toEqual(["10,3", "4,4"]));
    const [one, two] = [await cardOf(/lower:1/), await cardOf(/lower:2/)];
    await waitFor(() => expect(wide()).toEqual([]));
    fireEvent.pointerOver(within(two).getByRole("textbox", { name: "Across" }));
    await rest();
    // The whole suggestion is bright, and only the one it is about stands out.
    expect([outlined().bright.sort(), wide()]).toEqual([["10,3", "4,4"], ["10,3"]]);
    fireEvent.pointerLeave(two.closest("article") as HTMLElement);
    await rest();
    expect([outlined().bright, wide()]).toEqual([[], []]);
    act(() => within(one).getByRole("textbox", { name: "Across" }).focus());
    await rest();
    expect(wide()).toEqual(["4,4"]);
    // The keyboard is still there after the pointer went over another card.
    fireEvent.pointerOver(within(two).getByRole("textbox", { name: "Across" }));
    await rest();
    expect(wide()).toEqual(["10,3"]);
    fireEvent.pointerLeave(two.closest("article") as HTMLElement);
    await rest();
    expect(wide()).toEqual(["4,4"]);

    expect([isLit(one), isLit(two)]).toEqual([false, false]);
    point(10, 3);
    expect([isLit(one), isLit(two)]).toEqual([false, true]);
    // On the person as much as on their outline.
    point(2, 4);
    expect([isLit(one), isLit(two)]).toEqual([true, false]);
    fireEvent.pointerLeave(canvas());
    expect([isLit(one), isLit(two)]).toEqual([false, false]);
  });

  it("widens the outline also from a card about one record, until that goes away", async () => {
    const { suggest, own } = await start();
    const id = await suggest("lower:1", { x: 4 });
    await waitFor(() => expect(outlined().all).toEqual(["4,4"]));
    fireEvent.pointerOver(await screen.findByRole("textbox", { name: "Across" }));
    await rest();
    expect(wide()).toEqual(["4,4"]);
    // A card that goes away tells of no pointer leaving it.
    await own("changes_reject", id);
    await waitFor(() => expect(pointedAt.get("card")).toEqual([]));
  });

  it("lights the whole card for someone who is folded away in it", async () => {
    const { client } = await start();
    const at = { "hold:1": 4, "lower:1": 4, "lower:2": 10, "lower:3": 6 };
    await act(async () => {
      const edits = Object.entries(at).map(([entity_id, value]) => ({
        ...{ schema_id: "people", entity_id },
        fields: { x: { kind: "u8", value } },
      }));
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, edits };
      await client.invokeCommand("entity_batch_propose", asked);
    });
    await waitFor(() => expect(outlined().all).toEqual(["10,3", "4,4", "6,3"]));
    const card = screen.getByRole("article");
    const lit = () => [isLit(card), card.querySelectorAll("[data-lit]").length];
    const more = await screen.findByRole("button", { name: "Show 1 more person" });
    point(6, 3);
    expect(lit()).toEqual([true, 0]);
    point(4, 4);
    expect(lit()).toEqual([false, 1]);
    fireEvent.click(more);
    point(6, 3);
    expect(lit()).toEqual([false, 1]);
    // Folded again it is still there, out of sight.
    fireEvent.click(more);
    point(4, 4);
    point(6, 3);
    expect(lit()).toEqual([true, 0]);
  });

  it("lights the whole card when it is about one record, until the map goes", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    await waitFor(() => expect(outlined().all).toEqual(["4,4"]));
    const card = screen.getByRole("article");
    point(4, 4);
    expect(isLit(card)).toBe(true);
    // The map goes, and with it whoever is pointed at there.
    cleanup();
    expect(pointedAt.get("map")).toEqual([]);
  });
});

describe("Adjusting a suggestion on the map", () => {
  type At = readonly [number, number];
  const press = (kind: "pointerDown" | "pointerMove" | "pointerUp", at: At) =>
    act(() => {
      const more = { pointerId: 1, button: 0, buttons: kind === "pointerUp" ? 0 : 1 };
      fireEvent[kind](canvas(), { ...middleOf(...at), ...more });
    });
  const grab = async (from: At, to: At) => {
    press("pointerDown", from);
    press("pointerMove", to);
    await rest();
  };
  const drag = async (from: At, to: At) => {
    await grab(from, to);
    press("pointerUp", to);
    fireEvent.click(canvas(), middleOf(...to));
    await rest();
  };
  const click = async (...at: At) => {
    press("pointerDown", at);
    press("pointerUp", at);
    fireEvent.click(canvas(), middleOf(...at));
    await rest();
  };
  const key = (name: string) => fireEvent.keyDown(document.activeElement ?? window, { key: name });
  const review = () => screen.queryByRole("region", { name: "Review" });
  const inReview = async () => within(await screen.findByRole("region", { name: "Review" }));
  const box = async (name = "Across") =>
    (await inReview()).findByRole<HTMLInputElement>("textbox", { name });
  const shows = async (across: string, down: string) => {
    const [x, y] = [await box(), (await inReview()).queryByRole("textbox", { name: "Down" })];
    await waitFor(() => expect(x.value).toBe(across));
    if (y) expect((y as HTMLInputElement).value).toBe(down);
  };
  const isAt = (...squares: string[]) =>
    waitFor(() => expect(outlined().all).toEqual([...squares].sort()));
  const settled = ["commit", "reject"].map((how) => `changes_${how}`);

  it("opens a review from Show on map or by dragging the outline", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    await isAt("4,4");
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    await inReview();
    key("Escape");
    expect(review()).toBeNull();
    await drag([4, 4], [6, 6]);
    await shows("6", "6");
    await isAt("6,6");
    // Nobody is picked, and the drag stays with the suggestion.
    expect(document.querySelector('.crt-map-mark[aria-pressed="true"]')).toBeNull();
    expect(mark("MOSS WARDEN, 2 across, 4 down")).toBeTruthy();
    key("Escape");
    await isAt("6,6");
    // A click on it does the same, and picking the person does not.
    await click(6, 6);
    await inReview();
    await click(2, 4);
    expect(review()).toBeNull();
    expect(mark("MOSS WARDEN").getAttribute("aria-pressed")).toBe("true");
  });

  it("takes whoever stands there before an outline, except while that one is reviewed", async () => {
    const { suggest } = await start();
    await suggest("lower:2", { x: 2, y: 4 });
    await isAt("2,4");
    await drag([2, 4], [3, 4]);
    expect(review()).toBeNull();
    expect(mark("MOSS WARDEN, 3 across")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Show on map" }));
    await inReview();
    // They stand where the game has them again, under the outline.
    await drag([2, 4], [5, 5]);
    await isAt("5,5");
    await shows("5", "5");
    // Somebody else can't be taken along by mistake.
    await drag([2, 4], [9, 1]);
    expect(review()).not.toBeNull();
    key("Escape");
    expect(mark("MOSS WARDEN, 3 across")).toBeTruthy();
  });

  it("goes through the suggestions on one square with each click, and drags the open one", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 6, y: 6 });
    await suggest("lower:2", { x: 6, y: 6 });
    await isAt("6,6", "6,6");
    const about = async () => (await inReview()).getByRole("article").getAttribute("aria-label");
    await click(6, 6);
    const first = await about();
    await click(6, 6);
    const second = await about();
    expect(second).not.toBe(first);
    await drag([6, 6], [9, 6]);
    expect(await about()).toBe(second);
    await isAt("6,6", "9,6");
    await click(6, 6);
    expect(await about()).toBe(first);
  });

  it("approves with edits after a drag", async () => {
    const studio = await start();
    const edits = [
      ["lower:1", 4],
      ["lower:2", 10],
    ].map(([entity_id, value]) => ({
      schema_id: "people",
      entity_id,
      fields: { x: { kind: "u8", value } },
    }));
    await act(async () => {
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, edits };
      await studio.client.invokeCommand("entity_batch_propose", asked);
    });
    await isAt("10,3", "4,4");
    await drag([10, 3], [9, 6]);
    await isAt("4,4", "9,6");
    const before = studio.calls.length;
    const approve = await (await inReview()).findByRole<HTMLButtonElement>("button", {
      name: "Approve 2 people with edits",
    });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    await waitFor(() => expect(review()).toBeNull());
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across, 4 down")).toBeTruthy());
    expect(mark("Keeper of the Lower Lantern Stair, 9 across, 6 down")).toBeTruthy();
    const saves = studio.calls
      .slice(before)
      .filter(([name]) => name.endsWith("propose") || settled.includes(name));
    // Both records in one version, and then the agent's own is settled.
    expect(saves.map(([name]) => name)).toEqual([
      "entity_batch_propose",
      "changes_commit",
      "changes_reject",
    ]);
    expect((saves[0]?.[1] as { edits: unknown[] }).edits).toHaveLength(2);
    expect(studio.headRev()).toBe(1);
    // It was your own doing.
    expect(screen.queryByText("The review closed.")).toBeNull();
  });

  it("shows and saves the dragged place after a number was typed in the card", async () => {
    const { suggest, calls } = await start();
    await suggest("lower:1", { x: 4 });
    await isAt("4,4");
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    for (const typed of ["9", "abc", ""]) {
      const across = await box();
      act(() => across.focus());
      fireEvent.change(across, { target: { value: typed } });
      await rest();
      const from = outlined().all[0]?.split(",").map(Number) as unknown as At;
      await drag(from, [6, 5]);
      await shows("6", "5");
      await isAt("6,5");
      await drag([6, 5], [7, 6]);
      await shows("7", "6");
    }
    const approve = (await inReview()).getByRole<HTMLButtonElement>("button", { name: /^Approve/ });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    await waitFor(() => expect(mark("MOSS WARDEN, 7 across, 6 down")).toBeTruthy());
    expect(calls.filter(([name]) => name === "changes_commit")).toHaveLength(1);
  });

  it("does the same for your own change after a number was typed beside the map", async () => {
    await start();
    fireEvent.click(mark("MOSS WARDEN"));
    const across = await screen.findByRole<HTMLInputElement>("textbox", { name: "Across" });
    for (const [typed, from] of [
      ["9", [9, 4]],
      ["abc", [6, 5]],
    ] as const) {
      act(() => across.focus());
      fireEvent.change(across, { target: { value: typed } });
      await rest();
      await drag(from, [6, 5]);
      await drag([6, 5], [7, 5]);
      await drag([7, 5], [6, 5]);
      await waitFor(() => expect(across.value).toBe("6"));
      expect(mark("MOSS WARDEN, 6 across, 5 down")).toBeTruthy();
    }
  });

  it("moves with the arrow keys, also back to where it was suggested or stands", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 3 });
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    await shows("3", "4");
    await isAt("3,4");
    act(() => canvas().focus());
    expect(canvas().getAttribute("aria-keyshortcuts")).toContain("ArrowUp ");
    key("ArrowRight");
    key("ArrowRight");
    key("ArrowDown");
    await isAt("5,5");
    await shows("5", "5");
    key("ArrowUp");
    key("ArrowLeft");
    key("ArrowLeft");
    await isAt("3,4");
    const { findByRole } = await inReview();
    expect(await findByRole("button", { name: "Approve" })).toBeTruthy();
    // Put back to where they stand, it can still be seen and taken from there.
    key("ArrowLeft");
    await rest();
    await rest();
    await isAt("2,4");
    await drag([2, 4], [6, 4]);
    await isAt("6,4");
    // Nobody leaves the map.
    for (let i = 0; i < 9; i++) key("ArrowUp");
    await isAt("6,0");
  });

  it("lets go of a drag when the suggestion is answered meanwhile, and writes nothing", async () => {
    const { suggest, own } = await start();
    const id = await suggest("lower:1", { x: 4 });
    await isAt("4,4");
    await grab([4, 4], [6, 6]);
    await own("changes_reject", id);
    await waitFor(() => expect(review()).toBeNull());
    await isAt();
    press("pointerMove", [7, 7]);
    press("pointerUp", [7, 7]);
    await rest();
    expect(screen.getByText("The review closed.")).toBeTruthy();
    expect(screen.queryByText(/not saved/)).toBeNull();
    expect(mark("MOSS WARDEN, 2 across, 4 down")).toBeTruthy();
  });

  it("leaves an outline where it is while it is being saved", async () => {
    let save = () => {};
    const { suggest } = await start(async (name, _params, usual) => {
      if (name === "changes_commit")
        await new Promise<void>((done) => {
          save = done;
        });
      return usual();
    });
    await suggest("lower:1", { x: 4 });
    await isAt("4,4");
    await click(4, 4);
    const approve = (await inReview()).getByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    await rest();
    await grab([4, 4], [6, 6]);
    await isAt("4,4");
    press("pointerUp", [6, 6]);
    act(() => canvas().focus());
    // Not taken, so the key isn't used up either.
    expect(key("ArrowRight")).toBe(true);
    await isAt("4,4");
    await act(async () => save());
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across, 4 down")).toBeTruthy());
  });

  it("lets go of a drag when another review opens meanwhile", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    await suggest("lower:2", { x: 10 });
    await isAt("10,3", "4,4");
    await grab([4, 4], [6, 6]);
    await isAt("10,3", "6,6");
    const [other] = await screen.findAllByRole("button", { name: "Show on map" });
    fireEvent.click(other as HTMLElement);
    await shows("10", "3");
    press("pointerUp", [6, 6]);
    await rest();
    await isAt("10,3", "4,4");
    expect(screen.queryByText("Approve with edits")).toBeNull();
  });

  it("puts a held outline back when Approve is pressed, and saves nothing yet", async () => {
    const { suggest, calls } = await start();
    await suggest("lower:1", { x: 4 });
    await isAt("4,4");
    await click(4, 4);
    const approve = async () => {
      const button = (await inReview()).getByRole<HTMLButtonElement>("button", { name: "Approve" });
      await waitFor(() => expect(button.disabled).toBe(false));
      fireEvent.click(button);
      await rest();
    };
    await grab([4, 4], [6, 6]);
    await isAt("6,6");
    await approve();
    await isAt("4,4");
    press("pointerMove", [7, 7]);
    press("pointerUp", [7, 7]);
    await rest();
    await isAt("4,4");
    const saved = () => calls.filter(([name]) => name === "changes_commit").length;
    expect([saved(), review() !== null]).toEqual([0, true]);
    // Now it is what the map shows.
    await approve();
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across, 4 down")).toBeTruthy());
    expect([saved(), calls.filter(([name]) => name === "entity_propose").length]).toEqual([1, 1]);
  });

  it("shows which of several is open, and drags that one where two are on one square", async () => {
    const { client } = await start();
    const edits = ["lower:1", "lower:2"].map((entity_id) => ({
      ...{ schema_id: "people", entity_id },
      fields: { x: { kind: "u8", value: 6 }, y: { kind: "u8", value: 6 } },
    }));
    await act(async () => {
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, edits };
      await client.invokeCommand("entity_batch_propose", asked);
    });
    await isAt("6,6", "6,6");
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    const second = await (await inReview()).findByRole("button", { name: /lower:2/ });
    fireEvent.click(second);
    await rest();
    expect(wide()).toEqual(["6,6"]);
    await drag([6, 6], [9, 6]);
    expect(second.getAttribute("aria-pressed")).toBe("true");
    await isAt("6,6", "9,6");
    expect(wide()).toEqual(["9,6"]);
  });

  it("moves whoever was dragged last with the arrow keys", async () => {
    const { client } = await start();
    const edits = ["lower:1", "lower:2"].map((entity_id, i) => ({
      schema_id: "people",
      entity_id,
      fields: { x: { kind: "u8", value: 4 + 6 * i } },
    }));
    await act(async () => {
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, edits };
      await client.invokeCommand("entity_batch_propose", asked);
    });
    await isAt("10,3", "4,4");
    await click(4, 4);
    act(() => canvas().focus());
    key("ArrowDown");
    await isAt("10,3", "4,5");
    await drag([10, 3], [9, 6]);
    key("ArrowRight");
    await isAt("10,6", "4,5");
  });

  /** Three in one suggestion, of whom two are on this map. */
  const suggestThree = async (
    { client }: Awaited<ReturnType<typeof start>>,
    squares = ["10,3", "4,4"],
  ) => {
    const at = { "lower:1": 4, "lower:2": 10, "hold:1": 4 };
    const edits = Object.entries(at).map(([entity_id, value]) => ({
      ...{ schema_id: "people", entity_id },
      fields: { x: { kind: "u8", value } },
    }));
    await act(async () => {
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, edits };
      await client.invokeCommand("entity_batch_propose", asked);
    });
    // Nothing is drawn while the map is closed.
    if (canvas()) await isAt(...squares);
  };
  const showOnMap = async (name: string | RegExp = "Show on map") => {
    fireEvent.click(await screen.findByRole("button", { name }));
    await box();
    await rest();
  };
  /** With the keyboard, as a pointer would draw the map again by itself. */
  const goNext = async () => {
    const next = (await inReview()).getByRole("button", { name: "Next" });
    act(() => next.focus());
    await rest();
    fireEvent.click(next, { detail: 0 });
    await rest();
  };
  const chosen = async () =>
    (await inReview()).getByRole("button", { pressed: true, name: /^People/ }).textContent;

  it("moves the wide outline along to whoever is shown next", async () => {
    // All of the map is in view, as moving it would draw it again too.
    stubStageSize(1200, 900);
    await suggestThree(await start());
    await showOnMap();
    const before = view();
    expect(wide()).toEqual(["4,4"]);
    await goNext();
    expect(view()).toBe(before);
    expect([await chosen(), wide()]).toEqual(["People lower:2", ["10,3"]]);
  });

  it("moves nobody with the arrow keys while whoever is shown has no outline", async () => {
    await suggestThree(await start(undefined, false));
    // Refused, so it isn't known where that would be.
    const [first] = await screen.findAllByRole("textbox", { name: "Across" });
    fireEvent.change(first as HTMLElement, { target: { value: "99" } });
    await act(() => new Promise((done) => setTimeout(done, 150)));
    await showOnMap();
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    await isAt("10,3");
    act(() => canvas().focus());
    for (const _ of [1, 2]) key("ArrowDown");
    await rest();
    expect([await chosen(), wide()]).toEqual(["People lower:1", []]);
    await isAt("10,3");
    expect((await box()).value).toBe("99");
  });

  it("shows and moves the next one once the first has left the map", async () => {
    await suggestThree(
      await start(async (name, _params, usual) => {
        const found = await usual();
        if (name !== "change_preview") return found;
        const { records } = found as { records: PreviewRecord[] };
        const gone = records.map((record) =>
          record.entity_id === "lower:1" && record.after?.outcome?.place
            ? {
                ...record,
                after: {
                  ...record.after,
                  outcome: {
                    ...record.after.outcome,
                    place: {
                      ...record.after.outcome.place,
                      map: { schema_id: "maps", id: "hold" },
                    },
                  },
                },
              }
            : record,
        );
        return { ...(found as object), records: gone };
      }),
      ["10,3", "2,4"],
    );
    await showOnMap(/lower:1 leaves/);
    expect(await chosen()).toBe("People lower:2");
    expect(wide()).toEqual(["10,3"]);
    act(() => canvas().focus());
    key("ArrowDown");
    await isAt("10,4", "2,4");
  });

  it("puts a held outline back when the review goes on to someone else", async () => {
    await suggestThree(await start());
    await showOnMap();
    await grab([4, 4], [6, 6]);
    await isAt("10,3", "6,6");
    await goNext();
    await isAt("10,3", "4,4");
    press("pointerMove", [7, 7]);
    press("pointerUp", [7, 7]);
    await rest();
    expect(await chosen()).toBe("People lower:2");
    await isAt("10,3", "4,4");
    expect((await inReview()).queryByRole("button", { name: /with edits/ })).toBeNull();
  });

  it("opens the first of several with a double click, and stays there", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 6, y: 6 });
    await suggest("lower:2", { x: 6, y: 6 });
    await isAt("6,6", "6,6");
    const about = async () => (await inReview()).getByRole("article").getAttribute("aria-label");
    await click(6, 6);
    const first = await about();
    fireEvent.click(canvas(), { ...middleOf(6, 6), detail: 2 });
    fireEvent.doubleClick(canvas(), middleOf(6, 6));
    await rest();
    expect(await about()).toBe(first);
  });

  it("leaves one for only who is behind them where it is, and still moves the map", async () => {
    const { client } = await start();
    const fields = { level: { kind: "u8", value: 30 } };
    await act(async () => {
      const asked = { project_id: FAKE_PROJECT_ID, expected_revision: 0, fields };
      const enemy = { schema_id: "enemies", entity_id: "0" };
      await client.invokeCommand("entity_propose", { ...enemy, ...asked });
    });
    await isAt("2,4");
    await click(2, 4);
    expect(review()).toBeNull();
    expect(mark("MOSS WARDEN").getAttribute("aria-pressed")).toBe("true");
  });
});
