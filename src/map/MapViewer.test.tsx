// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { fakeMapLook } from "../testing/fakeMaps";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { formatVersionLabel } from "../ui/versionLabel";
import { MapViewer } from "./MapViewer";
import type { MapLook } from "./look";
import { METATILE_PX } from "./mapModel";
import { createMapStore } from "./mapStore";

afterEach(cleanup);

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;

/** The made-up game's maps. `answer` can replace any reply. */
function openMap(answer: Answer = (_name, _params, usual) => usual()) {
  const { client: fake } = createFakeStudio();
  const invokeCommand = vi.fn(async (name: string, params: Params) =>
    answer(name, params, () => fake.invokeCommand(name, params)),
  );
  const client: StudioClient = { ...fake, invokeCommand };
  const store = createMapStore();
  const onSelectLinkedEntity = vi.fn();
  const viewer = (headRev: number) => (
    <MapViewer
      client={client}
      projectId={FAKE_PROJECT_ID}
      headRev={headRev}
      store={store}
      onSelectLinkedEntity={onSelectLinkedEntity}
    />
  );
  const { rerender } = render(viewer(0));
  const asked = (name: string) =>
    invokeCommand.mock.calls.filter(([n]) => n === name).map(([, params]) => params);
  return {
    store,
    onSelectLinkedEntity,
    asked,
    showVersion: (rev: number) => rerender(viewer(rev)),
  };
}

const lookReply = (rev: unknown, look: MapLook | null) => ({
  project_id: FAKE_PROJECT_ID,
  rev,
  look,
});
const lower = (change: Partial<MapLook>): MapLook => {
  const look = fakeMapLook("lower");
  if (!look) throw new Error("no made-up map");
  return { ...look, ...change };
};

const canvas = (name = "Lower Stair") =>
  screen.findByLabelText<HTMLCanvasElement>(new RegExp(`^Map of ${name}`));
const row = (name: RegExp) => screen.findByRole("button", { name });
const chooser = () => screen.getByRole<HTMLInputElement>("combobox", { name: "Map" });
const picked = () =>
  screen
    .queryAllByRole("button", { pressed: true })
    .map((button) => button.querySelector("span")?.textContent);

/** Clicks a square at the first zoom, 2x. */
function clickSquare(map: HTMLCanvasElement, x: number, y: number) {
  const box = { left: 0, top: 0, width: map.width, height: map.height };
  vi.spyOn(map, "getBoundingClientRect").mockReturnValue(box as DOMRect);
  const at = (square: number) => (square + 0.5) * METATILE_PX * 2;
  fireEvent.click(map, { clientX: at(x), clientY: at(y) });
}

async function chooseMap(typed: string, name: string) {
  chooser().focus();
  fireEvent.input(chooser(), { target: { value: typed }, inputType: "insertText" });
  const option = await screen.findByRole("option", { name });
  const offered = screen.getAllByRole("option").map((each) => each.textContent?.replace("✓", ""));
  fireEvent.pointerDown(option);
  fireEvent.click(option);
  return offered;
}

describe("Picking on a map", () => {
  it("keeps the map open when someone is picked from the list", async () => {
    const { onSelectLinkedEntity } = openMap();
    const map = await canvas();
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(picked()).toEqual(["MOSS WARDEN"]);
    expect(onSelectLinkedEntity).not.toHaveBeenCalled();
    expect(await canvas()).toBe(map);
  });

  it("opens the linked record only when asked", async () => {
    const { onSelectLinkedEntity } = openMap();
    fireEvent.click(await row(/MOSS WARDEN/));
    fireEvent.click(screen.getByRole("button", { name: "Open linked record" }));
    const linked = { schemaId: "enemies", entityId: "0", label: null };
    expect(onSelectLinkedEntity).toHaveBeenCalledExactlyOnceWith(linked);
    fireEvent.click(await row(/Person 3/));
    expect(screen.queryByRole("button", { name: "Open linked record" })).toBeNull();
  });

  it("picks the next person when two share a square and it is clicked again", async () => {
    openMap();
    await row(/Person 3/);
    const map = await canvas();
    const click = () => {
      clickSquare(map, 8, 3);
      return picked();
    };
    expect(click()).toEqual(["Keeper of the Lower Lantern Stair"]);
    expect(click()).toEqual(["Person 3"]);
    expect(click()).toEqual(["Keeper of the Lower Lantern Stair"]);
    fireEvent.click(await row(/Person 3/));
    expect(picked()).toEqual(["Person 3"]);
    clickSquare(map, 1, 1);
    expect(picked()).toEqual([]);
  });

  it("lists everyone on this map when nothing is picked", async () => {
    const { asked } = openMap();
    const names = async (group: string) =>
      within(await screen.findByRole("list", { name: group }))
        .getAllByRole("button")
        .map((button) => button.querySelector("span")?.textContent);
    expect(await names("People")).toEqual([
      "MOSS WARDEN",
      "Keeper of the Lower Lantern Stair",
      "Person 3",
    ]);
    expect(await names("Doors")).toEqual(["Door"]);
    expect(await names("Signs")).toEqual(["Sign"]);
    expect(screen.queryByRole("list", { name: "Hidden items" })).toBeNull();
    expect(picked()).toEqual([]);
    expect(asked("entity_search").map((params) => params.schema_id)).toEqual(["maps"]);
  });

  it("moves through the whole list with the arrow keys, and Escape clears the pick", async () => {
    openMap();
    const last = await row(/Person 3/);
    last.focus();
    fireEvent.keyDown(last, { key: "ArrowDown" });
    const door = await row(/^Door/);
    expect(document.activeElement).toBe(door);
    expect(picked()).toEqual(["Door"]);
    fireEvent.keyDown(door, { key: "ArrowUp" });
    expect(document.activeElement).toBe(last);
    // Used here, so it must not also close the panel. The next one may.
    expect(fireEvent.keyDown(last, { key: "Escape" })).toBe(false);
    expect(picked()).toEqual([]);
    expect(fireEvent.keyDown(last, { key: "Escape" })).toBe(true);
  });

  it.each([/^Open linked record$/, /^Go to Hold$/])(
    "clears the pick when Escape is pressed on %s, and returns to its row",
    async (button) => {
      openMap();
      const picks = await row(button.test("Go to Hold") ? /^Door/ : /MOSS WARDEN/);
      fireEvent.click(picks);
      const inDetails = await row(button);
      inDetails.focus();
      expect(fireEvent.keyDown(inDetails, { key: "Escape" })).toBe(false);
      expect(picked()).toEqual([]);
      expect(document.activeElement).toBe(picks);
      expect(fireEvent.keyDown(picks, { key: "Escape" })).toBe(true);
    },
  );

  const viewerItself = () => screen.getByRole("region", { name: "Map viewer" });
  const without = (...gone: string[]) =>
    lower({ marks: lower({}).marks.filter((mark) => !gone.includes(mark.name)) });
  it.each([
    ["the row now in its place", /MOSS WARDEN/, without("MOSS WARDEN"), /^Keeper/],
    ["the last row when it was last", /^Sign/, without("Sign"), /^Door/],
    ["the viewer when nobody is left", /MOSS WARDEN/, lower({ marks: [] }), null],
    ["the viewer when the marks can't be read", /MOSS WARDEN/, null, null],
  ])("moves focus from a row that is gone to %s", async (_where, from, look, to) => {
    const { showVersion } = openMap((name, params, usual) =>
      name === "map_look" && params.rev === 1 ? lookReply(1, look) : usual(),
    );
    const gone = await row(from);
    gone.focus();
    showVersion(1);
    await waitFor(() => expect(gone.isConnected).toBe(false));
    expect(document.activeElement).toBe(to ? await row(to) : viewerItself());
  });

  it("moves focus from a row that went while the window was in the background", async () => {
    const { showVersion } = openMap((name, params, usual) =>
      name === "map_look" && params.rev === 1 ? lookReply(1, without("MOSS WARDEN")) : usual(),
    );
    const gone = await row(/MOSS WARDEN/);
    gone.focus();
    // Leaving the window blurs the row, but it stays the focused one.
    fireEvent.blur(gone);
    showVersion(1);
    await waitFor(() => expect(gone.isConnected).toBe(false));
    expect(document.activeElement).toBe(await row(/^Keeper/));
  });

  it("leaves focus alone when a row goes after focus has left it", async () => {
    const { showVersion } = openMap((name, params, usual) =>
      name === "map_look" && params.rev === 1 ? lookReply(1, without("MOSS WARDEN")) : usual(),
    );
    const gone = await row(/MOSS WARDEN/);
    gone.focus();
    gone.blur();
    showVersion(1);
    await waitFor(() => expect(gone.isConnected).toBe(false));
    expect(document.activeElement).toBe(document.body);
  });

  it("lets Escape through when the picked person is gone, and picks them again once back", async () => {
    const { showVersion } = openMap((name, params, usual) => {
      if (name !== "map_look" || params.rev === 0 || params.rev === 3) return usual();
      if (params.rev === 2) throw { code: "CODEC", message: "the list is damaged" };
      return lookReply(1, lower({ marks: lower({}).marks.slice(1) }));
    });
    fireEvent.click(await row(/MOSS WARDEN/));
    const pressEscape = (place: HTMLElement) => fireEvent.keyDown(place, { key: "Escape" });
    showVersion(1);
    await waitFor(() => expect(screen.queryByRole("button", { name: /MOSS WARDEN/ })).toBeNull());
    expect(pressEscape(await row(/Person 3/))).toBe(true);
    expect(pressEscape(await canvas())).toBe(true);
    showVersion(2);
    await screen.findByText(/the list is damaged/);
    expect(pressEscape(await canvas())).toBe(true);
    showVersion(3);
    await row(/MOSS WARDEN/);
    expect(picked()).toEqual(["MOSS WARDEN"]);
  });
});

describe("Finding a map", () => {
  it("finds a map by its name", async () => {
    openMap();
    await canvas();
    expect(chooser().value).toBe("Lower Stair");
    expect(await chooseMap("hold", "Hold")).toEqual(["Hold"]);
    expect(await canvas("Hold")).toBeTruthy();
    expect(chooser().value).toBe("Hold");
  });

  it("says what a door is, and goes to its map", async () => {
    openMap();
    fireEvent.click(await row(/^Door.*Hold$/));
    expect(screen.getByText("Goes to Hold. Doors can't be changed yet.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Go to Hold" }));
    expect(await canvas("Hold")).toBeTruthy();
    expect(picked()).toEqual([]);
    // The pressed button is gone, so focus must not fall back to the page.
    expect(document.activeElement).toBe(screen.getByRole("region", { name: "Map viewer" }));
  });

  it("keeps a door to a map that isn't listed, without a way to go there", async () => {
    const marks = lower({}).marks.map((m) => (m.kind === "door" ? { ...m, leads_to: "attic" } : m));
    openMap((name, params, usual) =>
      name === "map_look" ? lookReply(params.rev, lower({ marks })) : usual(),
    );
    fireEvent.click(await row(/^Door/));
    expect(picked()).toEqual(["Door"]);
    expect(screen.queryByRole("button", { name: /^Go to/ })).toBeNull();
  });

  it("offers no way to go to the map already open, but still says where the door leads", async () => {
    const note = "Goes to Lower Stair. Doors can't be changed yet.";
    const marks = lower({}).marks.map((m) =>
      m.kind === "door" ? { ...m, leads_to: "lower", note } : m,
    );
    openMap((name, params, usual) =>
      name === "map_look" ? lookReply(params.rev, lower({ marks })) : usual(),
    );
    fireEvent.click(await row(/^Door.*Lower Stair$/));
    expect(screen.getByText(note)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Go to/ })).toBeNull();
  });

  it("goes through either of two doors on one square", async () => {
    const doors = lower({}).marks.filter((mark) => mark.kind === "door");
    const marks = doors.flatMap((door) => [door, { ...door, leads_to: "attic" }]);
    openMap(async (name, params, usual) => {
      if (name === "map_look" && params.map_id === "lower")
        return lookReply(params.rev, lower({ marks }));
      if (name !== "entity_search") return usual();
      const listed = (await usual()) as { items: unknown[] };
      return { ...listed, items: [...listed.items, { id: "attic", label: "Attic" }] };
    });
    await row(/^Door.*Hold$/);
    const map = await canvas();
    clickSquare(map, 5, 7);
    expect(screen.getByRole("button", { name: "Go to Hold" })).toBeTruthy();
    clickSquare(map, 5, 7);
    expect(screen.getByRole("button", { name: "Go to Attic" })).toBeTruthy();
  });

  it("reads every page of the map list", async () => {
    const { asked } = openMap(async (name, params, usual) => {
      if (name !== "entity_search") return usual();
      const all = (await usual()) as { items: unknown[] };
      const from = Number(params.offset);
      const next = from + 1 < all.items.length ? from + 1 : null;
      const items = all.items.slice(from, from + 1);
      return { ...all, items, truncated: next !== null, next_offset: next };
    });
    await canvas();
    expect(await chooseMap("hold", "Hold")).toEqual(["Hold"]);
    expect(asked("entity_search").map((params) => params.offset)).toEqual([0, 1]);
  });
});

describe("What the map shows", () => {
  it("keeps focus on a zoom button at its limit, and says it is there", async () => {
    openMap();
    await canvas();
    for (const name of ["Zoom in", "Zoom out"]) {
      const button = screen.getByRole("button", { name });
      button.focus();
      for (let i = 0; i < 14; i++) fireEvent.click(button);
      expect(button.getAttribute("aria-disabled")).toBe("true");
      // A browser takes focus from a disabled button. This one only says that it is.
      expect(button.hasAttribute("disabled")).toBe(false);
      expect(document.activeElement).toBe(button);
    }
  });

  it("draws whole pixels at each zoom", async () => {
    openMap();
    const map = await canvas();
    expect([map.width, map.height]).toEqual([12 * METATILE_PX * 2, 8 * METATILE_PX * 2]);
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect([map.width, map.height]).toEqual([12 * METATILE_PX * 3, 8 * METATILE_PX * 3]);
  });

  it("keeps the pick when a newer version loads", async () => {
    const { showVersion } = openMap((name, params, usual) => {
      if (params.rev !== 1) return usual();
      if (name === "map_look") {
        const marks = lower({}).marks.map((m, i) => (i === 0 ? { ...m, x: 6, y: 4 } : m));
        return lookReply(1, lower({ marks }));
      }
      return usual();
    });
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(screen.getByText("2 across, 4 down")).toBeTruthy();
    showVersion(1);
    expect(await screen.findByText("6 across, 4 down")).toBeTruthy();
    expect(picked()).toEqual(["MOSS WARDEN"]);
  });

  /** Version 1 moves MOSS WARDEN. Its art and its marks each arrive when told to. */
  async function openWithSlowUpdate() {
    const arrive: Record<string, (fail?: object) => Promise<void>> = {};
    const { showVersion } = openMap((name, params, usual) => {
      if (params.rev !== 1 || name === "entity_search") return usual();
      const marks = lower({}).marks.map((m, i) => (i === 0 ? { ...m, x: 6 } : m));
      return new Promise((resolve, reject) => {
        arrive[name] = (failure) =>
          act(async () => {
            if (failure) reject(failure);
            else resolve(name === "map_look" ? lookReply(1, lower({ marks })) : usual());
            await new Promise((done) => setTimeout(done, 0));
          });
      });
    });
    await row(/MOSS WARDEN.*\(2, 4\)/);
    showVersion(1);
    await waitFor(() => expect(Object.keys(arrive)).toHaveLength(2));
    return arrive;
  }
  const shownVersion = () => {
    const label = screen.getByText(/2x/).textContent;
    return [0, 1].find((rev) => label === `${formatVersionLabel(rev)} · 2x`);
  };

  it.each([
    ["the art arrives first", "entity_get", "map_look"],
    ["the marks arrive first", "map_look", "entity_get"],
  ])("keeps the old version whole until the new one is, when %s", async (_what, first, second) => {
    const arrive = await openWithSlowUpdate();
    await arrive[first]?.();
    expect(shownVersion()).toBe(0);
    expect(screen.getByRole("button", { name: /MOSS WARDEN.*\(2, 4\)/ })).toBeTruthy();
    expect(
      await screen.findByText(`Loading ${formatVersionLabel(1)}…`, {}, { timeout: 3000 }),
    ).toBeTruthy();
    await arrive[second]?.();
    expect(shownVersion()).toBe(1);
    expect(screen.getByRole("button", { name: /MOSS WARDEN.*\(6, 4\)/ })).toBeTruthy();
    expect(screen.queryByText(/^Loading/)).toBeNull();
  });

  it.each([
    ["before", ["map_look", "entity_get"]],
    ["after", ["entity_get", "map_look"]],
  ])("shows no old marks when the new ones fail %s the art arrives", async (_when, order) => {
    const arrive = await openWithSlowUpdate();
    for (const name of order) {
      // Until both are in, the old version stays whole.
      expect(shownVersion()).toBe(0);
      expect(screen.getByRole("button", { name: /MOSS WARDEN.*\(2, 4\)/ })).toBeTruthy();
      await arrive[name]?.(name === "map_look" ? { code: "CODEC", message: "damaged" } : undefined);
    }
    expect(shownVersion()).toBe(1);
    expect(await canvas()).toBeTruthy();
    expect(screen.queryByRole("list", { name: "People" })).toBeNull();
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });

  it("says it is still finding who is on a map just opened", async () => {
    openMap((name, _params, usual) => (name === "map_look" ? new Promise(() => {}) : usual()));
    expect(await canvas()).toBeTruthy();
    expect(
      await screen.findByText("Finding who is on this map…", {}, { timeout: 3000 }),
    ).toBeTruthy();
  });

  it("ignores a map that arrives after another was chosen", async () => {
    const late: (() => void)[] = [];
    openMap((_name, params, usual) => {
      const isFirst = params.entity_id === "lower" || params.map_id === "lower";
      if (!isFirst) return usual();
      return new Promise((resolve) => late.push(() => resolve(usual())));
    });
    await waitFor(() => expect(late).toHaveLength(2));
    await chooseMap("hold", "Hold");
    await canvas("Hold");
    await act(async () => {
      for (const arrive of late) arrive();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(await canvas("Hold")).toBeTruthy();
    expect((await canvas("Hold")).width).toBe(6 * METATILE_PX * 2);
    expect(screen.queryByRole("button", { name: /MOSS WARDEN/ })).toBeNull();
  });

  it("shows no other map while the one just chosen loads", async () => {
    openMap((_name, params, usual) =>
      params.entity_id === "hold" || params.map_id === "hold" ? new Promise(() => {}) : usual(),
    );
    await row(/MOSS WARDEN/);
    await chooseMap("hold", "Hold");
    expect(screen.getByText("Loading map…")).toBeTruthy();
    expect(screen.queryByLabelText(/^Map of/)).toBeNull();
    expect(screen.queryByRole("button", { name: /MOSS WARDEN/ })).toBeNull();
  });

  it("shows the map without marks when map_look fails", async () => {
    openMap((name, _params, usual) => {
      if (name === "map_look") throw { code: "CODEC", message: "the list is damaged" };
      return usual();
    });
    expect(await canvas()).toBeTruthy();
    const alerts = await screen.findAllByRole("alert");
    expect(alerts.map((alert) => alert.textContent)).toEqual([
      "What is on this map can't be shown: the list is damaged",
    ]);
    expect(screen.queryByRole("list", { name: "People" })).toBeNull();
  });

  it("shows a newer version's art at once when the old art couldn't be read", async () => {
    const { showVersion } = openMap((name, params, usual) => {
      if (name === "entity_get" && params.rev === 0) return Promise.reject({ message: "Damaged" });
      if (name === "map_look" && params.rev === 1) return new Promise(() => {});
      return usual();
    });
    expect(await screen.findByText(/This map can't be loaded/)).toBeTruthy();
    await act(() => new Promise((done) => setTimeout(done, 0)));
    showVersion(1);
    expect(await canvas()).toBeTruthy();
    expect(screen.queryByText(/This map can't be loaded/)).toBeNull();
  });

  it("says a newer version is loading instead of keeping the old error", async () => {
    let arrive = () => {};
    const { showVersion } = openMap((name, params, usual) => {
      if (name !== "entity_get") return usual();
      if (params.rev === 0) return Promise.reject({ message: "Damaged" });
      return new Promise((resolve) => {
        arrive = () => resolve(usual());
      });
    });
    expect(await screen.findByText(/This map can't be loaded/)).toBeTruthy();
    // The marks settle too, so nothing of the old version is still on its way.
    await act(() => new Promise((done) => setTimeout(done, 0)));
    showVersion(1);
    expect(screen.getByText("Loading map…")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(shownVersion()).toBe(1);
    await act(async () => arrive());
    expect(await canvas()).toBeTruthy();
  });

  it("refuses marks that belong to another version", async () => {
    openMap((name, _params, usual) => (name === "map_look" ? lookReply(7, lower({})) : usual()));
    expect((await screen.findByRole("alert")).textContent).toContain("a different map");
    expect(await canvas()).toBeTruthy();
  });

  it("says in plain words that a map is too large for marks", async () => {
    openMap(async (name, _params, usual) => {
      if (name === "map_look")
        throw { code: "INVALID_PARAMS", message: "Ask for a window with x and y" };
      if (name !== "entity_get") return usual();
      const reply = (await usual()) as { record: { fields: object } };
      const fields = {
        ...reply.record.fields,
        width: { kind: "u32", value: 129 },
        metatile_grid: { kind: "bytes", value: new Array(129 * 8 * 2).fill(0) },
      };
      return { ...reply, record: { ...reply.record, fields } };
    });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "This map is too large to show what is on it.",
    );
    expect((await canvas()).width).toBe(129 * METATILE_PX * 2);
  });
});

describe("When maps can't be read", () => {
  it("keeps the map list when one map fails", async () => {
    openMap((name, _params, usual) => {
      if (name === "entity_get") throw { code: "CODEC", message: "corrupt map" };
      return usual();
    });
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toBe("This map can't be loaded: corrupt map"),
    );
    expect(chooser().value).toBe("Lower Stair");
  });

  it("says when a version has no maps, and forgets the old map and pick", async () => {
    const { store, showVersion } = openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name !== "entity_search" || params.rev !== 1) return reply;
      return { ...(reply as object), items: [], total: 0 };
    });
    fireEvent.click(await row(/MOSS WARDEN/));
    showVersion(1);
    expect(await screen.findByText("This version has no maps.")).toBeTruthy();
    expect(store.getSnapshot()).toMatchObject({ mapId: null, pick: null });
    expect(screen.queryByText("Loading map…")).toBeNull();
    expect(screen.queryByLabelText(/^Map of/)).toBeNull();
    showVersion(2);
    expect(await canvas()).toBeTruthy();
  });

  it("says that the list failed instead of loading forever", async () => {
    openMap(() => {
      throw { code: "IO", message: "list unavailable" };
    });
    expect((await screen.findByRole("alert")).textContent).toContain("list unavailable");
    expect(screen.queryByText("Loading map…")).toBeNull();
  });

  it("still shows the open map when a later list fails", async () => {
    const { showVersion } = openMap((name, params, usual) => {
      if (name === "entity_search" && params.rev === 1)
        throw { code: "IO", message: "list unavailable" };
      return usual();
    });
    await canvas();
    showVersion(1);
    await waitFor(() =>
      expect(screen.getAllByRole("alert")[0]?.textContent).toContain("list unavailable"),
    );
    expect(await canvas()).toBeTruthy();
  });

  it.each([
    ["answers", (usual: () => Promise<unknown>) => usual()],
    ["fails", () => Promise.reject({ message: "list unavailable" })],
  ])("ignores an older version's list that %s late", async (_how, settle) => {
    let arrive = () => {};
    const { showVersion } = openMap(async (name, params, usual) => {
      if (name !== "entity_search") return usual();
      if (params.rev === 0)
        return new Promise((resolve) => {
          arrive = () => resolve(settle(usual));
        });
      const listed = (await usual()) as { items: { id: string }[] };
      return { ...listed, items: listed.items.map((m) => ({ ...m, label: `New ${m.id}` })) };
    });
    showVersion(1);
    await waitFor(() => expect(chooser().value).toBe("New lower"));
    await act(async () => {
      arrive();
      await new Promise((done) => setTimeout(done, 0));
    });
    expect(chooser().value).toBe("New lower");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("drops the list's error once a newer version's list loads", async () => {
    const { showVersion } = openMap((name, params, usual) => {
      if (name === "entity_search" && params.rev === 1)
        throw { code: "IO", message: "list unavailable" };
      return usual();
    });
    await canvas();
    showVersion(1);
    expect(await screen.findByText(/list unavailable/)).toBeTruthy();
    showVersion(2);
    await waitFor(() => expect(screen.queryByText(/list unavailable/)).toBeNull());
    expect(await canvas()).toBeTruthy();
  });
});
