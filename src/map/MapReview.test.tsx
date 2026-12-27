// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

beforeEach(() => {
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;
type Fields = Record<string, number | number[]>;
const SAVES = /propose$|^changes_/;

/** The made-up game with a map open, unless it isn't `atMap`. */
async function start(
  answer: Answer = (_n, _p, usual) => usual(),
  atMap = true,
  mode: StudioClient["mode"] = "preview",
) {
  const capabilities = ["map_view", "entity_read", "entity_edit", "byte_diff"].map((kind) => ({
    kind,
    available: true,
    reason: null,
  }));
  const studio = createFakeStudio({ capabilities: capabilities as never });
  const sent: [string, Params][] = [];
  const client: StudioClient = {
    ...studio.client,
    mode,
    invokeCommand: async (name, params) => {
      if (SAVES.test(name)) sent.push([name, params]);
      return answer(name, params, () => studio.client.invokeCommand(name, params));
    },
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  if (atMap) {
    fireEvent.click(rail("Map"));
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
  }
  const project_id = FAKE_PROJECT_ID;
  /** Sent past `client`, as the agent does it. */
  const outside = async (name: string, params: Params) => {
    let made = { id: "" };
    await act(async () => {
      const all = { project_id, expected_revision: studio.headRev(), ...params };
      made = (await studio.client.invokeCommand(name, all)) as typeof made;
    });
    await rest();
    return made.id;
  };
  const wire = (fields: Fields) =>
    Object.fromEntries(
      Object.entries(fields).map(([name, value]) => [
        name,
        { kind: Array.isArray(value) ? "bytes" : "u8", value },
      ]),
    );
  const suggest = (entity_id: string, fields: Fields, schema_id = "people") =>
    outside("entity_propose", { schema_id, entity_id, fields: wire(fields) });
  const settle = (how: "commit" | "reject", proposal_id: string) =>
    outside(`changes_${how}`, { proposal_id, reason: "No" });
  return { ...studio, sent, outside, suggest, settle, names: () => sent.map(([name]) => name) };
}

const rest = (ms = 40) => act(() => new Promise((done) => setTimeout(done, ms)));
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const chat = () => within(screen.getByRole("main", { name: "Agent chat" }));
const review = () => screen.queryByRole("region", { name: "Review" });
const inReview = async () => within(await screen.findByRole("region", { name: "Review" }));
const press = async (within: { findByRole: typeof screen.findByRole }, name: string | RegExp) => {
  const button = await within.findByRole<HTMLButtonElement>("button", { name });
  await waitFor(() => expect(button.disabled).toBe(false));
  act(() => button.focus());
  fireEvent.click(button);
};
/** The cards' buttons once each has one, as a card gets it only when its people are known. */
const showButtons = async (count: number) => {
  const all = () => chat().getAllByRole("button", { name: "Show on map" });
  await waitFor(() => expect(all()).toHaveLength(count));
  return all();
};
const open = async () => {
  await press(chat(), "Show on map");
  const found = await inReview();
  await found.findByRole("textbox", { name: "Across" });
  await rest();
  return found;
};
const type = (input: HTMLElement, value: string) => {
  act(() => input.focus());
  fireEvent.change(input, { target: { value } });
};
const pressEscape = () => fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
const onPage = () => document.activeElement === document.body;

describe("A review on the map", () => {
  it("opens beside the map from Show on map, on the map they are on, and picks nobody", async () => {
    const { suggest } = await start(undefined, false);
    await suggest("hold:1", { x: 4 });
    await open();
    expect(canvas().getAttribute("aria-label")).toContain("Map of Hold,");
    expect(document.querySelector('.crt-map-mark[aria-pressed="true"]')).toBeNull();
    // The keyboard is where the review is.
    expect(review()?.contains(document.activeElement)).toBe(true);
    pressEscape();
    expect(review()).toBeNull();
    await waitFor(() => expect(screen.getByRole("heading", { name: "On this map" })).toBeTruthy());
  });

  it("opens the person as they are when they are picked, and says a suggestion is waiting", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    fireEvent.click(mark("MOSS WARDEN"));
    const own = await screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
    expect(within(own).getByRole<HTMLInputElement>("textbox", { name: "Across" }).value).toBe("2");
    expect(review()).toBeNull();
    await screen.findByText(/A suggestion is waiting/);
    await press(screen, "Review it");
    expect(await (await inReview()).findByRole("button", { name: "Approve" })).toBeTruthy();
    // Picked again, they are as they are once more.
    fireEvent.click(mark("MOSS WARDEN"));
    await waitFor(() => expect(review()).toBeNull());
    expect(screen.getByRole("form", { name: "Changes to MOSS WARDEN" })).toBeTruthy();
  });

  it("says that one for only who is behind them waits, but has no map to show it on", async () => {
    const { suggest } = await start();
    await suggest("0", { level: 30 }, "enemies");
    await chat().findByRole("button", { name: "Approve" });
    expect(chat().queryByRole("button", { name: "Show on map" })).toBeNull();
    fireEvent.click(mark("MOSS WARDEN"));
    await screen.findByText(/A suggestion is waiting/);
    expect(screen.queryByRole("button", { name: "Review it" })).toBeNull();
  });

  it("has one Approve button while reviewing", async () => {
    const { suggest, names } = await start();
    await suggest("lower:1", { x: 4 });
    // Records holds the same suggestion, with a form around it.
    fireEvent.click(mark("MOSS WARDEN"));
    await press(within(document.querySelector(".crt-map-scroll") as HTMLElement), "Open record");
    const records = await screen.findByLabelText("Records panel");
    await within(records).findByRole("button", { name: "Approve" });
    const everywhere = () => screen.queryAllByRole("button", { name: /^Approve/, hidden: true });
    const usable = () => everywhere().filter((el) => !el.closest("[hidden]"));
    expect(usable()).toHaveLength(2);
    await open();
    expect(usable()).toHaveLength(1);
    expect(review()?.contains(usable()[0] as HTMLElement)).toBe(true);
    expect(chat().getByText("Reviewing on the map")).toBeTruthy();
    // Pressed all the same, by a script or a key, the others do nothing.
    for (const button of everywhere()) if (button !== usable()[0]) fireEvent.click(button);
    for (const input of document.querySelectorAll("[hidden] input"))
      fireEvent.keyDown(input, { key: "Enter" });
    await rest(150);
    expect(names()).toEqual([]);
    pressEscape();
    // The map has taken the place of Records, so the chat has the only one again.
    await waitFor(() => expect(usable()).toHaveLength(1));
    expect(chat().getByRole("button", { name: "Approve" })).toBe(usable()[0]);
    expect(screen.queryByText("Reviewing on the map")).toBeNull();
  });

  it("brings the card back with your changes when the review closes", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4, badge: [1, 9] });
    const badge = await chat().findByRole<HTMLInputElement>("textbox", { name: "Badge" });
    type(badge, "0");
    type(await chat().findByRole("textbox", { name: "Across" }), "5");
    const found = await open();
    const across = found.getByRole<HTMLInputElement>("textbox", { name: "Across" });
    expect(across.value).toBe("5");
    // Half typed, it is no value yet, so only the card has it.
    expect(found.getByRole<HTMLInputElement>("textbox", { name: "Badge" }).value).not.toBe("0");
    type(across, "7");
    await found.findByRole("button", { name: "Approve with edits" });
    await press(found, /Close review/);
    expect(review()).toBeNull();
    const card = () => chat().getByRole<HTMLInputElement>("textbox", { name: "Across" });
    await waitFor(() => expect(card().value).toBe("7"));
    expect(badge.isConnected && badge.value).toBe("0");
    // Back where it was opened from.
    expect(document.activeElement).toBe(chat().getByRole("button", { name: "Show on map" }));
  });

  it("closes the review when the map is closed or another tool opens", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    const ends = [
      () => fireEvent.click(rail("Map")),
      () => fireEvent.click(rail("Records")),
      () => fireEvent.click(screen.getByRole("button", { name: "Close side panel" })),
    ];
    for (const end of ends) {
      await open();
      end();
      await chat().findByRole("button", { name: "Approve" });
      expect(screen.queryByText("Reviewing on the map")).toBeNull();
      fireEvent.click(rail("Map"));
      await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
      expect(review()).toBeNull();
      fireEvent.click(rail("Map"));
    }
  });

  it("closes when the suggestion is settled or out of date elsewhere, and says why", async () => {
    const { suggest, settle } = await start();
    const own = await suggest("lower:1", { x: 4 });
    await open();
    await settle("reject", own);
    await waitFor(() => expect(review()).toBeNull());
    expect(screen.getByText("The review closed.").parentElement?.textContent).toBe(
      "The review closed. The suggestion was rejected.",
    );
    expect(onPage()).toBe(false);

    const next = await suggest("lower:1", { x: 5 });
    await open();
    expect(screen.queryByText("The review closed.")).toBeNull();
    await settle("commit", next);
    await screen.findByText("The suggestion was approved.");
    expect(review()).toBeNull();

    const other = await suggest("lower:2", { x: 9 });
    await suggest("lower:1", { x: 6 });
    fireEvent.click((await showButtons(2))[1] as HTMLElement);
    await inReview();
    await settle("commit", other);
    const why = await screen.findByText("The review closed.");
    expect(why.parentElement?.textContent).toMatch(/It was made for v1, but the game is now v2\./);
    expect(review()).toBeNull();
    expect(onPage()).toBe(false);
  });

  it("closes when it expires, with nothing else going on", async () => {
    let expires_at = 0;
    const { suggest } = await start(async (name, _params, usual) => {
      const found = await usual();
      if (name !== "proposal_list" || expires_at === 0) return found;
      return (found as object[]).map((p) => ({ ...p, expires_at }));
    });
    const second = Math.ceil(Date.now() / 1000);
    const clock = vi.spyOn(Date, "now").mockReturnValue(second * 1000 - 200);
    expires_at = second + 1;
    await suggest("lower:1", { x: 4 });
    await open();
    clock.mockReturnValue(second * 1000 + 1000);
    await waitFor(() => expect(review()).toBeNull(), { timeout: 3000 });
    expect(screen.getAllByText(/It has expired/).length).toBeGreaterThan(0);
  });

  it("keeps your own unsaved changes apart from the suggestion's", async () => {
    const { suggest, settle } = await start();
    fireEvent.click(mark("MOSS WARDEN"));
    const own = () => screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
    type(await within(await own()).findByRole("textbox", { name: "Across" }), "7");
    type(within(await own()).getByRole("textbox", { name: "Badge" }), "0");
    await waitFor(() => expect(mark("MOSS WARDEN, 7 across")).toBeTruthy());
    const id = await suggest("lower:1", { x: 4 });
    const found = await open();
    // Set aside: the map has them as the game does, and nothing of yours can be saved here.
    expect(mark("MOSS WARDEN, 2 across")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
    type(found.getByRole("textbox", { name: "Across" }), "5");
    await found.findByRole("button", { name: "Approve with edits" });
    await settle("reject", id);
    await waitFor(() => expect(review()).toBeNull());
    const back = within(await own());
    expect(back.getByRole<HTMLInputElement>("textbox", { name: "Across" }).value).toBe("7");
    expect(back.getByRole<HTMLInputElement>("textbox", { name: "Badge" }).value).toBe("0");
    expect(mark("MOSS WARDEN, 7 across")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
  });

  it("asks before another map would lose your changes, and opens nothing if you keep them", async () => {
    const { suggest } = await start();
    fireEvent.click(mark("MOSS WARDEN"));
    const own = await screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
    type(await within(own).findByRole("textbox", { name: "Across" }), "7");
    await suggest("hold:1", { x: 4 });
    await press(chat(), "Show on map");
    const question = await screen.findByRole("dialog", { name: /^Discard/ });
    fireEvent.click(within(question).getByRole("button", { name: /Keep/ }));
    await rest();
    expect([review(), canvas().getAttribute("aria-label")]).toEqual([
      null,
      expect.stringContaining("Lower Stair"),
    ]);
  });

  it("asks before approving another suggestion would lose half-typed text in the review", async () => {
    const { suggest, headRev } = await start();
    await suggest("lower:1", { x: 4, badge: [1, 9] });
    await open();
    type(await (await inReview()).findByRole("textbox", { name: "Badge" }), "1z");
    await suggest("lower:2", { x: 6 });
    // The reviewed one is folded, so this is the other's.
    await press(chat(), "Approve");
    const question = within(await screen.findByRole("dialog", { name: "Save a new version?" }));
    fireEvent.click(question.getByRole("button", { name: "Keep editing" }));
    await rest();
    const badge = (await inReview()).getByRole<HTMLInputElement>("textbox", { name: "Badge" });
    expect([headRev(), badge.value]).toEqual([0, "1z"]);
  });

  it("gives the card back when the map can't be drawn", async () => {
    const { suggest } = await start((name, params, usual) => {
      if (name === "entity_get" && params.entity_id === "hold")
        return Promise.reject({ code: "INTERNAL", message: "no art" });
      return usual();
    });
    await suggest("hold:1", { x: 4 });
    await press(chat(), "Show on map");
    await screen.findByText(/This map can't be loaded/);
    // However often it is asked for.
    for (let i = 0; i < 3; i++) {
      await chat().findByRole("button", { name: "Approve" });
      expect(screen.queryByText("Reviewing on the map")).toBeNull();
      await press(chat(), "Show on map");
      await rest();
    }
  });

  it("gives the card back in a game without maps", async () => {
    let hasMaps = true;
    const { suggest } = await start(async (_name, params, usual) => {
      const answer = (await usual()) as { items: unknown[] };
      return params.schema_id === "maps" && !hasMaps ? { ...answer, items: [] } : answer;
    }, false);
    await suggest("lower:1", { x: 4 });
    hasMaps = false;
    for (let i = 0; i < 2; i++) {
      await press(chat(), "Show on map");
      await screen.findByText("This version has no maps.");
      await chat().findByRole("button", { name: "Approve" });
      expect([review(), screen.queryByText("Reviewing on the map")]).toEqual([null, null]);
    }
  });

  it("approves once for each press, and not again while Enter is held", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    await press(chat(), "Show on map");
    const approve = (await inReview()).getByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    // The browser clicks a button for each key-down that isn't prevented.
    const clicks = [false, true].map((repeat) =>
      fireEvent.keyDown(approve, { key: "Enter", repeat }),
    );
    expect(clicks).toEqual([true, false]);
  });

  it("takes the focus once a slow map is there", async () => {
    let draw = () => {};
    const slow = new Promise<void>((done) => {
      draw = done;
    });
    const { suggest } = await start(async (name, params, usual) => {
      if (name === "entity_get" && params.entity_id === "hold") await slow;
      return usual();
    });
    await suggest("hold:1", { x: 4 });
    await press(chat(), "Show on map");
    await rest();
    expect(review()).toBeNull();
    await act(async () => draw());
    await inReview();
    await waitFor(() => expect(review()?.contains(document.activeElement)).toBe(true));
  });

  it("explains nothing when the new version is read before your own approval is confirmed", async () => {
    const { suggest } = await start(async (name, _params, usual) => {
      const answer = await usual();
      if (name === "changes_commit") await new Promise((done) => setTimeout(done, 80));
      return answer;
    });
    for (const edited of [false, true]) {
      await suggest("lower:1", { x: edited ? 6 : 4 });
      const found = await open();
      if (edited) type(found.getByRole("textbox", { name: "Across" }), "5");
      await press(found, edited ? "Approve with edits" : "Approve");
      await waitFor(() => expect(review()).toBeNull());
      await rest(120);
      expect(screen.queryByText("The review closed.")).toBeNull();
      expect(onPage()).toBe(false);
    }
    expect(mark("MOSS WARDEN, 5 across")).toBeTruthy();
  });

  it("approves by keyboard alone", async () => {
    const { suggest, names, headRev } = await start();
    await suggest("lower:1", { x: 4 });
    const found = await open();
    const approve = found.getByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    // Nothing between where the focus is and the button takes Tab out of the review.
    const stops = [...(review()?.querySelectorAll("button, input") ?? [])];
    expect(stops.indexOf(document.activeElement as HTMLElement)).toBe(0);
    act(() => approve.focus());
    fireEvent.click(approve);
    fireEvent.click(approve);
    await waitFor(() => expect(review()).toBeNull());
    expect([names(), headRev()]).toEqual([["changes_commit"], 1]);
    // It was your own doing, so there is nothing to explain.
    expect(screen.queryByText("The review closed.")).toBeNull();
    expect(onPage()).toBe(false);
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across")).toBeTruthy());
  });

  it("stays open with the reason when it can't be saved, and takes no other press meanwhile", async () => {
    let fail = (_: object) => {};
    const { suggest, names } = await start((name, _params, usual) => {
      if (name !== "changes_commit") return usual();
      return new Promise((_, no) => {
        fail = no;
      });
    });
    await suggest("lower:1", { x: 4 });
    const found = await open();
    await press(found, "Approve");
    await waitFor(() => expect(names()).toEqual(["changes_commit"]));
    expect(found.getByRole<HTMLButtonElement>("button", { name: "Reject" }).disabled).toBe(true);
    await act(async () => fail({ code: "INTERNAL", message: "disk is full" }));
    await found.findByText("disk is full");
    expect(review()?.contains(document.activeElement)).toBe(true);
    expect(found.getByRole<HTMLButtonElement>("button", { name: "Approve" }).disabled).toBe(false);
  });

  it("closes quietly once you reject it there", async () => {
    const { suggest, names } = await start();
    await suggest("lower:1", { x: 4 });
    await press(await open(), "Reject");
    await waitFor(() => expect(review()).toBeNull());
    expect(names()).toEqual(["changes_reject"]);
    expect(screen.queryByText("The review closed.")).toBeNull();
    expect(onPage()).toBe(false);
  });

  it("gives a reason only for the review it is about", async () => {
    const { suggest, settle } = await start();
    const id = await suggest("lower:1", { x: 4 });
    await suggest("lower:1", { x: 5 });
    const show = async (count: number) => {
      fireEvent.click((await showButtons(count))[0] as HTMLElement);
      await inReview();
      await rest();
    };
    await show(2);
    await settle("reject", id);
    await screen.findByText("The review closed.");
    await show(1);
    pressEscape();
    expect(review()).toBeNull();
    expect(screen.queryByText("The review closed.")).toBeNull();
  });

  describe("asks before an approval puts what you changed in another out of date", () => {
    const ask = async (how: "Save anyway" | "Keep editing", isSettled: boolean) => {
      const { suggest, settle, headRev } = await start();
      await suggest("lower:2", { x: 9 });
      type(await chat().findByRole("textbox", { name: "Across" }), "8");
      const id = await suggest("lower:1", { x: 4 });
      const [, show] = (await showButtons(2)) as [HTMLElement, HTMLElement];
      act(() => show.focus());
      fireEvent.click(show);
      await press(await inReview(), "Approve");
      const question = await screen.findByRole("dialog", { name: "Save a new version?" });
      if (isSettled) await settle("reject", id);
      const answer = within(question).getByRole("button", { name: how });
      act(() => answer.focus());
      fireEvent.click(answer);
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      if (how === "Save anyway" || isSettled) await waitFor(() => expect(review()).toBeNull());
      await rest(100);
      return { headRev };
    };

    it.each([
      ["Save anyway", false],
      ["Save anyway", true],
      ["Keep editing", true],
    ] as const)("and keeps the focus after %s, also when it was settled: %s", async (how, is) => {
      const { headRev } = await ask(how, is);
      expect(headRev()).toBe(is ? 0 : 1);
      expect(onPage()).toBe(false);
    });
  });

  it("does nothing more while Enter is held on what opens or closes it", async () => {
    const { suggest } = await start();
    await suggest("lower:1", { x: 4 });
    const show = await chat().findByRole("button", { name: "Show on map" });
    /** Whether the browser would press it. */
    const hold = (on: HTMLElement, repeat = true) =>
      fireEvent.keyDown(on, { key: "Enter", repeat });
    expect([hold(show, false), hold(show)]).toEqual([true, false]);
    const close = (await open()).getByRole("button", { name: /Close review/ });
    expect([hold(close, false), hold(close)]).toEqual([true, false]);
    pressEscape();
    fireEvent.click(mark("MOSS WARDEN"));
    const again = await screen.findByRole("button", { name: "Review it" });
    expect([hold(again, false), hold(again)]).toEqual([true, false]);
  });

  it("ends with its project, also when the next has a suggestion of the same name", async () => {
    const { suggest } = await start(
      async (name, params, usual) => {
        if (name === "rom_library_list") return { items: [], next_offset: null };
        const answer = (await usual()) as { project: object };
        if (name === "project_list") {
          const more = { layer: 1, profile_id: null, profile_title: null, downgrade_reason: null };
          const [project] = answer as unknown as object[];
          return [{ ...project, ...more, id: "other", title: "Other" }];
        }
        if (params.project_id !== "other") return answer;
        if (/^project_(get|open)$/.test(name))
          return { ...answer, project: { ...answer.project, id: "other" } };
        return "project_id" in answer ? { ...answer, project_id: "other" } : answer;
      },
      true,
      "tauri",
    );
    await suggest("lower:1", { x: 4 });
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Open Other" }));
    await waitFor(() => expect(review()).toBeNull());
    await screen.findByRole("main", { name: "Agent chat" });
    await chat().findByRole("button", { name: "Approve" });
    await waitFor(() => expect(review()).toBeNull());
    expect(screen.queryByText("Reviewing on the map")).toBeNull();
  });
});

describe("A review of several people", () => {
  type Edit = readonly [id: string, fields: Fields, schema?: string];
  /** Three on two maps, of whom two have the same fight, which changes too. */
  const THREE: readonly Edit[] = [
    ["lower:1", { x: 4 }],
    ["lower:2", { x: 10 }],
    ["hold:1", { x: 4 }],
    ["0", { level: 30 }, "enemies"],
  ];
  const suggestAll = ({ outside }: Awaited<ReturnType<typeof start>>, edits = THREE) =>
    outside("entity_batch_propose", {
      edits: edits.map(([entity_id, fields, schema_id = "people"]) => ({
        schema_id,
        entity_id,
        fields: Object.fromEntries(
          Object.entries(fields).map(([name, value]) => [name, { kind: "u8", value }]),
        ),
      })),
    });
  const [MOSS, KEEPER, HOLD] = ["People lower:1", "People lower:2", "People hold:1"];
  const who = () => within(screen.getByRole("navigation", { name: "Who this changes" }));
  const choose = async (name: string | RegExp) => {
    fireEvent.click(who().getByRole("button", { name }));
    await rest();
  };
  const chosen = () => who().getByRole("button", { pressed: true }).textContent;
  /** Whose values can be seen. */
  const shown = () =>
    within(review() as HTMLElement)
      .getAllByRole("group")
      .map((group) => group.getAttribute("aria-labelledby"))
      .flatMap((id) => (id ? document.getElementById(id)?.textContent : []));
  const isOn = (map: string) =>
    waitFor(() => expect(canvas()?.getAttribute("aria-label")).toContain(`Map of ${map},`));
  const across = async () =>
    (await inReview()).findByRole<HTMLInputElement>("textbox", { name: "Across" });
  const approve = async (name: string) => {
    const button = await (await inReview()).findByRole<HTMLButtonElement>("button", { name });
    await waitFor(() => expect(button.disabled).toBe(false));
    return button;
  };

  it("folds after three people", async () => {
    // The fight is theirs, so it isn't a fourth.
    const studio = await start();
    await suggestAll(studio);
    const names = () => chat().queryAllByRole("heading", { level: 5 });
    await waitFor(() => expect(names()).toHaveLength(4));
    expect(chat().queryByRole("button", { name: /^Show \d/ })).toBeNull();
    await suggestAll(studio, [...THREE, ["lower:3", { x: 9 }]]);
    const more = await chat().findByRole("button", { name: "Show 1 more person" });
    expect(names()).toHaveLength(8);
    fireEvent.click(more);
    expect(names()).toHaveLength(9);
    expect(more.textContent).toBe("Show fewer people");
    expect(chat().getByRole("button", { name: "Approve 4 people" })).toBeTruthy();
  });

  it("lists everyone a suggestion changes and steps through them", async () => {
    await suggestAll(await start());
    await open();
    expect(
      who()
        .getAllByRole("group")
        .map((map) => map.getAttribute("aria-label")),
    ).toEqual(["Lower Stair", "Hold"]);
    expect(chosen()).toBe(MOSS);
    // With what is behind them, which is listed once.
    expect(shown()).toEqual([MOSS, "Moss Guard"]);
    const step = (name: string) => who().getByRole<HTMLButtonElement>("button", { name });
    act(() => step("Next").focus());
    await choose("Next");
    expect([chosen(), shown(), who().getByText("2 of 3") !== null]).toEqual([
      KEEPER,
      [KEEPER],
      true,
    ]);
    await choose("Previous");
    expect(chosen()).toBe(MOSS);
    // There is nobody before the first, and the keyboard stays where it is.
    expect(step("Previous").getAttribute("aria-disabled")).toBe("true");
    await choose("Previous");
    expect([chosen(), document.activeElement === step("Next")]).toEqual([MOSS, true]);
  });

  it("goes to another map for someone changed there", async () => {
    await suggestAll(await start());
    await open();
    type(await across(), "5");
    const next = who().getByRole("button", { name: "Next" });
    act(() => next.focus());
    await choose("Next");
    await choose("Next");
    await isOn("Hold");
    expect([chosen(), shown()]).toEqual([HOLD, [HOLD]]);
    // The review never went away, so nor did the keyboard or what was changed.
    expect(document.activeElement).toBe(next);
    await approve("Approve 3 people with edits");
    await choose(MOSS);
    await isOn("Lower Stair");
    expect((await across()).value).toBe("5");
  });

  it("says Approve 3 people, and saves all of them as one version", async () => {
    const studio = await start();
    await suggestAll(studio);
    await chat().findByRole("button", { name: "Approve 3 people" });
    await open();
    fireEvent.click(await approve("Approve 3 people"));
    await waitFor(() => expect(review()).toBeNull());
    expect([studio.names(), studio.headRev()]).toEqual([["changes_commit"], 1]);

    await suggestAll(studio, [
      ["lower:1", { x: 5 }],
      ["lower:2", { x: 9 }],
      ["hold:1", { x: 5 }],
      ["1", { level: 31 }, "enemies"],
    ]);
    await open();
    await choose(HOLD);
    await isOn("Hold");
    type(await across(), "2");
    fireEvent.click(await approve("Approve 3 people and 1 record with edits"));
    await waitFor(() => expect(review()).toBeNull());
    expect(studio.names().slice(1)).toEqual([
      "entity_batch_propose",
      "changes_commit",
      "changes_reject",
    ]);
    const { edits } = studio.sent[1]?.[1] as { edits: { entity_id: string }[] };
    expect(edits.map(({ entity_id }) => entity_id)).toEqual(["lower:1", "lower:2", "hold:1", "1"]);
    expect(studio.headRev()).toBe(2);
    expect(onPage()).toBe(false);
  });

  const pictures = () => chat().queryAllByRole("button", { name: /^Show on map: / });
  it("draws one still picture per map, and opens the review from it", async () => {
    await suggestAll(await start());
    await waitFor(() => expect(pictures()).toHaveLength(2));
    expect(pictures().map((picture) => picture.getAttribute("aria-label"))).toEqual([
      `Show on map: Lower Stair. ${MOSS} goes to 4 across, 4 down. ${KEEPER} goes to 10 across, 3 down.`,
      `Show on map: Hold. ${HOLD} goes to 4 across, 1 down.`,
    ]);
    fireEvent.click(pictures()[1] as HTMLElement);
    await inReview();
    await isOn("Hold");
    await waitFor(() => expect(chosen()).toBe(HOLD));
    // The map itself is there, so the review has no pictures.
    expect(document.querySelectorAll(".crt-map-still")).toHaveLength(2);
    expect(pictures()).toHaveLength(0);
  });

  it("says in a picture's name only who changes, and how many more", async () => {
    const lower = { schema_id: "maps", id: "lower" };
    const studio = await start(async (name, _params, usual) => {
      const found = await usual();
      if (name !== "change_preview") return found;
      // Whoever is in the Hold comes from there, so four are about this map.
      const words = JSON.stringify(found);
      const hold = JSON.stringify({ schema_id: "maps", id: "hold" });
      return JSON.parse(words.replaceAll(hold, JSON.stringify(lower)));
    });
    await suggestAll(studio, [...THREE.slice(0, 3), ["lower:3", { x: 9 }]]);
    await waitFor(() => expect(pictures()).toHaveLength(1));
    const name = () => pictures()[0]?.getAttribute("aria-label");
    const [moss, others] = [
      `${MOSS} goes to 4 across, 4 down.`,
      `${KEEPER} goes to 10 across, 3 down. ${HOLD} goes to 4 across, 1 down.`,
    ];
    expect(name()).toBe(`Show on map: Lower Stair. ${moss} ${others} And 1 more.`);
    // Put back where they stand, nothing changes about them any more.
    type((await chat().findAllByRole("textbox", { name: "Across" }))[0] as HTMLElement, "2");
    const last = "People lower:3 goes to 9 across, 3 down.";
    expect(name()).toBe(`Show on map: Lower Stair. ${others} ${last}`);
  });

  it("gives a trainer-only suggestion no picture and no Show on map", async () => {
    await suggestAll(await start(), [["0", { level: 30 }, "enemies"]]);
    await chat().findByRole("button", { name: "Approve" });
    await rest();
    expect(chat().queryByRole("button", { name: /Show on map/ })).toBeNull();
    expect(document.querySelector(".crt-map-still")).toBeNull();
  });

  it("shows the map of someone folded away once they are there", async () => {
    await suggestAll(await start(), [
      ["lower:1", { x: 4 }],
      ["lower:2", { x: 10 }],
      ["lower:3", { x: 9 }],
      ["hold:1", { x: 4 }],
    ]);
    const more = await chat().findByRole("button", { name: "Show 1 more person" });
    expect(pictures()).toHaveLength(1);
    fireEvent.click(more);
    expect(pictures()).toHaveLength(2);
  });

  it("keeps the card working when a map can't be drawn", async () => {
    await suggestAll(
      await start((name, params, usual) => {
        if (name === "entity_get" && params.entity_id === "hold")
          return Promise.reject({ code: "INTERNAL", message: "no art" });
        return usual();
      }),
    );
    await waitFor(() => expect(pictures()).toHaveLength(1));
    const approve = chat().getByRole<HTMLButtonElement>("button", { name: "Approve 3 people" });
    expect(approve.disabled).toBe(false);
    expect(chat().getByRole("button", { name: "Show on map" })).toBeTruthy();
  });

  it("only shows the picture once the suggestion is approved", async () => {
    await suggestAll(await start());
    await waitFor(() => expect(pictures()).toHaveLength(2));
    const approve = await chat().findByRole("button", { name: "Approve 3 people" });
    fireEvent.click(approve);
    const label = `Lower Stair. ${MOSS} goes to 4 across, 4 down. ${KEEPER} goes to 10 across, 3 down.`;
    expect(await chat().findByRole("img", { name: label })).toBeTruthy();
    expect(pictures()).toHaveLength(0);
  });

  it("keeps the fields of whoever you looked at, and what is typed there", async () => {
    await suggestAll(await start());
    await open();
    const box = await across();
    type(box, "5");
    await choose(HOLD);
    await isOn("Hold");
    await choose(MOSS);
    await isOn("Lower Stair");
    // The same one, as text that isn't a value yet is only kept there.
    expect(await across()).toBe(box);
    expect(box.value).toBe("5");
  });

  it("goes back to whoever you had picked, with your changes, once it closes elsewhere", async () => {
    const studio = await start();
    fireEvent.click(mark("MOSS WARDEN"));
    const own = () => screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
    type(await within(await own()).findByRole("textbox", { name: "Across" }), "7");
    const id = await suggestAll(studio);
    for (const isSettled of [false, true]) {
      await open();
      await choose(HOLD);
      // Nothing of yours is lost by looking, so nothing is asked.
      await isOn("Hold");
      await waitFor(() => expect(mark("MOSS WARDEN, 3 across")).toBeTruthy());
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(screen.queryByText("Can't be saved here.")).toBeNull();
      expect(document.querySelector('.crt-map-mark[aria-pressed="true"]')).toBeNull();
      if (isSettled) await studio.settle("reject", id);
      else pressEscape();
      await waitFor(() => expect(review()).toBeNull());
      await isOn("Lower Stair");
      const box = await within(await own()).findByRole<HTMLInputElement>("textbox", {
        name: "Across",
      });
      expect(box.value).toBe("7");
      expect(onPage()).toBe(false);
    }
    expect(screen.getByText("The suggestion was rejected.")).toBeTruthy();
  });

  it("stays on the open map for someone who is on that one too", async () => {
    const maps = ["hold", "lower"].map((id) => ({ schema_id: "maps", id }));
    await suggestAll(
      await start(async (name, _params, usual) => {
        const found = (await usual()) as { records: { entity_id: string; after: object }[] };
        if (name !== "change_preview") return found;
        const share = (each: (typeof found.records)[number]) =>
          each.entity_id === "hold:1"
            ? { ...each, after: { ...each.after, shared: { text: "", records: maps } } }
            : each;
        return { ...found, records: found.records.map(share) };
      }),
    );
    await open();
    await choose(HOLD);
    await rest(150);
    await isOn("Lower Stair");
    expect(chosen()).toBe(HOLD);
  });

  it("brings the name of whoever is chosen into view in the list", async () => {
    const brought: (string | null)[] = [];
    Element.prototype.scrollIntoView = function () {
      brought.push(this.textContent);
    };
    try {
      await suggestAll(await start());
      await open();
      brought.length = 0;
      await choose("Next");
      expect(brought).toEqual([KEEPER]);
      // Tab reaches those that aren't chosen too.
      fireEvent.keyUp(who().getByRole("button", { name: HOLD }), { key: "Tab" });
      expect(brought).toEqual([KEEPER, HOLD]);
    } finally {
      Reflect.deleteProperty(Element.prototype, "scrollIntoView");
    }
  });

  it("counts in its title as on its button, and names someone it is all about", async () => {
    const studio = await start();
    await suggestAll(studio);
    await chat().findByRole("button", { name: "Approve 3 people" });
    // Four records, as one of them is behind two of these.
    const card = chat().getByRole("article", { name: "Suggestion for 3 people" });
    expect(within(card).getByRole("heading", { level: 4 }).textContent).toBe("3 people");
    await suggestAll(studio, [THREE[0] as Edit, THREE[3] as Edit]);
    expect(await chat().findByRole("article", { name: `Suggestion for ${MOSS}` })).toBeTruthy();
    await suggestAll(studio, [...THREE.slice(0, 2), ["1", { level: 31 }, "enemies"]]);
    const all = { name: "Suggestion for 2 people and 1 record" };
    expect(await chat().findByRole("article", all)).toBeTruthy();
    expect(chat().getByRole("button", { name: "Approve 2 people and 1 record" })).toBeTruthy();
  });

  it("asks before half-typed text of yours is lost on the way to another map", async () => {
    await suggestAll(await start());
    fireEvent.click(mark("MOSS WARDEN"));
    const own = () => screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
    const box = async (name: string) =>
      within(await own()).findByRole<HTMLInputElement>("textbox", { name });
    type(await box("Across"), "7");
    const badge = await box("Badge");
    const was = badge.value;
    type(badge, "0");
    await open();
    // On this map it is only out of sight.
    await choose(KEEPER);
    expect(screen.queryByRole("dialog")).toBeNull();
    const ask = async (answer: string) => {
      const next = who().getByRole("button", { name: "Next" });
      act(() => next.focus());
      await choose("Next");
      const dialog = await screen.findByRole("dialog", { name: "Discard unsaved edits?" });
      expect(within(dialog).getByText(/^What you were typing isn't a value yet/)).toBeTruthy();
      fireEvent.click(within(dialog).getByRole("button", { name: answer }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      await waitFor(() => expect(document.activeElement).toBe(next));
    };
    await ask("Keep editing");
    await isOn("Lower Stair");
    expect([chosen(), badge.isConnected, badge.value]).toEqual([KEEPER, true, "0"]);
    await ask("Discard edits");
    await isOn("Hold");
    expect(chosen()).toBe(HOLD);
    // Values of yours are no text, so they come along.
    pressEscape();
    await isOn("Lower Stair");
    expect([(await box("Across")).value, (await box("Badge")).value]).toEqual(["7", was]);
  });

  it("keeps the focus when the suggestion is settled while it asks", async () => {
    const studio = await start();
    const id = await suggestAll(studio);
    fireEvent.click(mark("MOSS WARDEN"));
    const own = await screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
    type(await within(own).findByRole("textbox", { name: "Badge" }), "0");
    await open();
    act(() => who().getByRole("button", { name: HOLD }).focus());
    await choose(HOLD);
    const dialog = await screen.findByRole("dialog", { name: "Discard unsaved edits?" });
    await studio.settle("reject", id);
    fireEvent.click(within(dialog).getByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await rest();
    expect([review(), onPage()]).toEqual([null, false]);
  });

  it("says who in the list no longer changes", async () => {
    await suggestAll(await start(), THREE.slice(0, 3));
    await open();
    type(await across(), "2");
    await approve("Approve 2 people with edits");
    const names = () =>
      who()
        .getAllByRole("button", { name: /^People/ })
        .map((each) => each.textContent);
    expect(names()).toEqual([`${MOSS}, no change`, KEEPER, HOLD]);
  });

  it("calls a closed suggestion what its card called it", async () => {
    const studio = await start();
    const id = await suggestAll(studio);
    await chat().findByRole("article", { name: "Suggestion for 3 people" });
    await studio.settle("reject", id);
    expect(await chat().findByText("Suggestion for 3 people rejected")).toBeTruthy();
  });

  it("shows whoever was picked when their suggestion is opened from there", async () => {
    await suggestAll(await start());
    fireEvent.click(mark("KEEPER"));
    await press(screen, "Review it");
    await inReview();
    await waitFor(() => expect(chosen()).toBe(KEEPER));
  });

  it("stays on the map it went to when you had nobody picked, and ends with another you choose", async () => {
    await suggestAll(await start());
    await open();
    await choose(HOLD);
    await isOn("Hold");
    pressEscape();
    await isOn("Hold");
    expect(review()).toBeNull();
    await press(chat(), "Show on map");
    await isOn("Lower Stair");
    await inReview();
    const chooser = screen.getByRole("combobox", { name: "Map" });
    act(() => chooser.focus());
    fireEvent.input(chooser, { target: { value: "hold" }, inputType: "insertText" });
    const option = await screen.findByRole("option", { name: "Hold" });
    fireEvent.pointerDown(option);
    fireEvent.click(option);
    await isOn("Hold");
    expect(review()).toBeNull();
  });

  it("still lists and counts someone whose map can't be drawn, and goes on from there", async () => {
    await suggestAll(
      await start((name, params, usual) => {
        if (name === "entity_get" && params.entity_id === "hold")
          return Promise.reject({ code: "INTERNAL", message: "no art" });
        return usual();
      }),
    );
    await open();
    await choose(HOLD);
    await screen.findByText(/This map can't be loaded/);
    expect([chosen(), (await across()).value]).toEqual([HOLD, "4"]);
    await approve("Approve 3 people");
    await choose(MOSS);
    await isOn("Lower Stair");
    expect(review()).not.toBeNull();
  });

  it("counts everyone and keeps the plain word for one", async () => {
    const studio = await start();
    await suggestAll(studio, [THREE[0] as Edit, THREE[3] as Edit]);
    await chat().findByRole("button", { name: "Approve" });
    await open();
    expect(screen.queryByRole("navigation", { name: "Who this changes" })).toBeNull();
    expect(shown()).toEqual([MOSS, "Moss Guard"]);
  });
});
