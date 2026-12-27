// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { fakeMapLook } from "../testing/fakeMaps";
import { stubMotion } from "../testing/fakeMotion";
import { pictureReply, stubDrawing } from "../testing/fakePictures";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { formatVersionLabel } from "../ui/versionLabel";
import { MapViewer } from "./MapViewer";
import type { MapLook } from "./look";
import { METATILE_PX } from "./mapModel";
import { createMapStore } from "./mapStore";

// Lower Stair is 12 by 8 squares, so all of it fits here at 2x.
beforeEach(() => stubStageSize(400, 300));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;

/** The made-up game's maps. `answer` can replace any reply. */
function openMap(answer: Answer = (_name, _params, usual) => usual(), store = createMapStore()) {
  const { client: fake } = createFakeStudio();
  const invokeCommand = vi.fn(async (name: string, params: Params) =>
    answer(name, params, () => fake.invokeCommand(name, params)),
  );
  const pictures = vi.fn<NonNullable<StudioClient["pictures"]>>(async ({ ids }) =>
    pictureReply(ids.map(() => 1)),
  );
  const client: StudioClient = { ...fake, invokeCommand, pictures };
  const onSelectLinkedEntity = vi.fn();
  const onLeave = vi.fn((run: () => void) => run());
  const viewer = (headRev: number) => (
    <MapViewer
      client={client}
      projectId={FAKE_PROJECT_ID}
      headRev={headRev}
      store={store}
      onSelectLinkedEntity={onSelectLinkedEntity}
      // Nobody can be changed here. MapEditor.test.tsx has that.
      schemas={[]}
      capabilities={[]}
      edits={{
        onSaving: () => {},
        hasOwn: () => false,
        onStay: () => {},
        onLeave,
        onStep: (run) => run(),
        onBeforeCommit: (run) => run(),
        onUnsavedChange: () => {},
      }}
      onCommitted={() => {}}
      onNotify={() => {}}
    />
  );
  const { rerender } = render(viewer(0));
  const asked = (name: string) =>
    invokeCommand.mock.calls.filter(([n]) => n === name).map(([, params]) => params);
  return {
    store,
    onSelectLinkedEntity,
    onLeave,
    asked,
    pictures,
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

const without = (...gone: string[]) =>
  lower({ marks: lower({}).marks.filter((mark) => !gone.includes(mark.name)) });

const canvas = (name = "Lower Stair") =>
  screen.findByLabelText<HTMLCanvasElement>(new RegExp(`^Map of ${name}`));
/** In the list. Everyone on the map has a button there as well. */
const rows = (name: RegExp) =>
  screen.queryAllByRole("button", { name }).filter((button) => !button.matches(".crt-map-mark"));
const row = (name: RegExp) =>
  waitFor(() => {
    const [found, ...more] = rows(name);
    if (!found || more.length > 0) throw new Error(`${more.length + 1} rows for ${name}`);
    return found;
  });
/** On the map, in the order Tab reaches them. */
const onMap = () =>
  [...document.querySelectorAll<HTMLElement>(".crt-map-mark")].map((button) => ({
    button,
    says: button.getAttribute("aria-label"),
  }));
/** Off, but still able to hold focus. */
const isOff = (name: string) =>
  screen.getByRole("button", { name }).getAttribute("aria-disabled") === "true";
const chooser = () => screen.getByRole<HTMLInputElement>("combobox", { name: "Map" });
const picked = () =>
  [...document.querySelectorAll(".crt-map-picked h3")].map((name) => name.textContent);
const wayBack = () => screen.getByRole("button", { name: "‹ On this map" });

/** Clicks a square of Lower Stair at its first zoom, 2x, where it sits in the middle. */
function clickSquare(map: HTMLCanvasElement, x: number, y: number) {
  const at = (square: number) => (square + 0.5) * METATILE_PX * 2;
  const [left, top] = [(400 - 12 * METATILE_PX * 2) / 2, (300 - 8 * METATILE_PX * 2) / 2];
  fireEvent.click(map, { clientX: left + at(x), clientY: top + at(y) });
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
  it.each(["art", "marks"])(
    "shows someone picked elsewhere in the view you left, when the map's %s come last",
    async (last) => {
      const tell: (() => void)[] = [];
      vi.stubGlobal(
        "ResizeObserver",
        class {
          constructor(readonly run: () => void) {}
          observe(el: Element) {
            if (el.matches(".crt-map-stage")) tell.push(this.run);
          }
          unobserve() {}
          disconnect() {}
        },
      );
      stubStageSize(0, 0);
      const store = createMapStore();
      const camera = { cx: 170, cy: 100, zoom: 8 };
      const pick = { mapId: "lower", key: "people#lower:1", bring: true };
      store.dispatch({ type: "pick", pick });
      store.dispatch({ type: "rest", mapId: "lower", camera, least: 0.5 });
      store.dispatch({ type: "follow", follow: "free" });
      let release = () => {};
      const held = new Promise<void>((resolve) => {
        release = resolve;
      });
      openMap(async (name, params, usual) => {
        const isArt = name === "entity_get" && params.schema_id === "maps";
        if (last === "art" ? isArt : name === "map_look") await held;
        return usual();
      }, store);
      await act(() => new Promise((done) => setTimeout(done, 20)));
      expect(picked()).toEqual([]);
      release();
      await waitFor(() => expect(picked()).toEqual(["MOSS WARDEN"]));
      expect(store.getSnapshot().camera).toEqual(camera);
      stubStageSize(400, 300);
      act(() => {
        for (const run of tell) run();
      });
      const { cx = 0, cy = 0, zoom } = store.getSnapshot().camera ?? {};
      expect(zoom).toBe(8);
      expect(Math.abs(cx - 2.5 * METATILE_PX)).toBeLessThanOrEqual(25 - 8);
      expect(Math.abs(cy - 4.5 * METATILE_PX)).toBeLessThanOrEqual(18.75 - 8);
    },
  );

  it("keeps the map open when someone is picked from the list", async () => {
    const { onSelectLinkedEntity } = openMap();
    const map = await canvas();
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(picked()).toEqual(["MOSS WARDEN"]);
    expect(onSelectLinkedEntity).not.toHaveBeenCalled();
    expect(await canvas()).toBe(map);
  });

  it("opens the person's record only when asked", async () => {
    const { onSelectLinkedEntity } = openMap();
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(onSelectLinkedEntity).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Open record" }));
    const person = { schemaId: "people", entityId: "lower:1", label: "MOSS WARDEN" };
    expect(onSelectLinkedEntity).toHaveBeenCalledExactlyOnceWith(person);
    fireEvent.click(wayBack());
    // A door is no record.
    fireEvent.click(await row(/^Door/));
    expect(screen.queryByRole("button", { name: "Open record" })).toBeNull();
  });

  it("puts whoever is picked in the place of the list, and starts at the way back", async () => {
    openMap();
    const moss = await row(/MOSS WARDEN/);
    const list = moss.closest(".crt-map-scroll") as HTMLElement;
    moss.focus();
    list.scrollTop = 90;
    fireEvent.click(moss);
    expect(rows(/\(\d+, \d+\)/)).toEqual([]);
    expect(document.activeElement).toBe(wayBack());
    expect([list.contains(wayBack()), list.scrollTop]).toEqual([true, 0]);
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
  });

  it("keeps the pick when you click empty ground", async () => {
    openMap();
    fireEvent.click(await row(/MOSS WARDEN/));
    const map = await canvas();
    clickSquare(map, 1, 1);
    clickSquare(map, -1, 1);
    expect(picked()).toEqual(["MOSS WARDEN"]);
    fireEvent.keyDown(map, { key: "Escape" });
    expect(picked()).toEqual([]);
  });

  it("brings someone picked in the list into view, and stays put when they already are", async () => {
    const { store } = openMap();
    const camera = () => store.getSnapshot().camera;
    await row(/MOSS WARDEN/);
    for (let i = 0; i < 4; i++) fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(camera()).toEqual({ cx: 96, cy: 64, zoom: 4 });
    // On square 2, 4 from 32 to 48 across. 50 of the map's pixels fit on each side, 2 of them for the rings.
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(camera()).toEqual({ cx: 80, cy: 64, zoom: 4 });
    fireEvent.click(wayBack());
    fireEvent.click(await row(/^Keeper/));
    expect(camera()).toEqual({ cx: 96, cy: 64, zoom: 4 });
    fireEvent.click(wayBack());
    fireEvent.click(await row(/^Sign/));
    expect(camera()).toEqual({ cx: 96, cy: 64, zoom: 4 });
    // Picking on the map never moves it.
    const before = camera();
    fireEvent.click(await canvas(), { clientX: 1, clientY: 160 });
    expect(camera()).toBe(before);
  });

  it("brings someone picked elsewhere into view once they are on screen, and only then", async () => {
    let arrive = () => {};
    const { store, showVersion } = openMap((name, params, usual) => {
      if (name !== "map_look" || params.rev !== 1) return usual();
      return new Promise((resolve) => {
        arrive = () => resolve(usual());
      });
    });
    const camera = () => store.getSnapshot().camera;
    const pick = (key: string, bring: boolean) =>
      act(() => store.dispatch({ type: "pick", pick: { mapId: "lower", key, bring } }));
    await row(/MOSS WARDEN/);
    for (let i = 0; i < 4; i++) fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(camera()).toEqual({ cx: 96, cy: 64, zoom: 4 });
    pick("people#gone", true);
    expect([camera()?.cx, picked()]).toEqual([96, []]);
    pick("people#lower:1", false);
    expect(camera()?.cx).toBe(96);
    pick("people#lower:1", true);
    expect(camera()).toEqual({ cx: 80, cy: 64, zoom: 4 });
    // Once is enough: the map is yours to move again, also through a new version.
    for (let i = 0; i < 9; i++)
      fireEvent.keyDown(screen.getByLabelText(/^Map of/), { key: "ArrowRight", shiftKey: true });
    const mine = camera();
    expect(mine?.cx).toBeGreaterThan(100);
    showVersion(1);
    await act(() => new Promise((done) => setTimeout(done, 0)));
    await act(async () => arrive());
    expect(camera()).toEqual(mine);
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

  it("moves along the list with the arrow keys without picking", async () => {
    const { store } = openMap();
    const first = await row(/MOSS WARDEN/);
    first.focus();
    const press = (key: string) => {
      const from = document.activeElement as HTMLElement;
      const wasTaken = !fireEvent.keyDown(from, { key });
      return [document.activeElement?.querySelector("span")?.textContent, wasTaken];
    };
    expect(press("ArrowDown")).toEqual(["Keeper of the Lower Lantern Stair", true]);
    expect(press("ArrowDown")).toEqual(["Person 3", true]);
    // From one group into the next, and no further than either end.
    for (const name of ["Door", "Sign", "Sign"]) expect(press("ArrowDown")).toEqual([name, true]);
    expect(press("ArrowUp")).toEqual(["Door", true]);
    expect([picked(), store.getSnapshot().pick]).toEqual([[], null]);
    // Nobody is picked, so this one closes the panel.
    expect(press("Escape")).toEqual(["Door", false]);
  });

  it("goes back to the list with focus on the same person", async () => {
    openMap();
    const places: (readonly [RegExp, () => HTMLElement])[] = [
      [/^Person 3/, wayBack],
      [/^MOSS WARDEN/, () => screen.getByRole("button", { name: "Open record" })],
      [/^Door/, () => screen.getByRole("button", { name: "Go to Hold" })],
      [/^Sign/, () => screen.getByLabelText(/^Map of/)],
      [/^Keeper/, () => onMap()[0]?.button as HTMLElement],
    ];
    for (const [name, from] of places) {
      fireEvent.click(await row(name));
      from().focus();
      // Used here, so it must not also close the panel. The next one may.
      expect(fireEvent.keyDown(from(), { key: "Escape" })).toBe(false);
      const back = await row(name);
      expect([picked(), document.activeElement]).toEqual([[], back]);
      expect(fireEvent.keyDown(back, { key: "Escape" })).toBe(true);
    }
    fireEvent.click(await row(/^Person 3/));
    fireEvent.click(wayBack());
    expect(document.activeElement).toBe(await row(/^Person 3/));
  });

  it("closes the open list of maps with Escape before it goes back", async () => {
    openMap();
    fireEvent.click(await row(/MOSS WARDEN/));
    chooser().focus();
    fireEvent.input(chooser(), { target: { value: "hold" }, inputType: "insertText" });
    await screen.findByRole("option", { name: "Hold" });
    fireEvent.keyDown(chooser(), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("option")).toBeNull());
    expect(picked()).toEqual(["MOSS WARDEN"]);
    // Held down, it closed the list and does no more.
    fireEvent.keyDown(chooser(), { key: "Escape", repeat: true });
    expect(picked()).toEqual(["MOSS WARDEN"]);
    fireEvent.keyDown(chooser(), { key: "Escape" });
    expect(picked()).toEqual([]);
  });

  it("asks only once to go back with Escape on the map", async () => {
    const { onLeave } = openMap();
    fireEvent.click(await row(/MOSS WARDEN/));
    onLeave.mockClear();
    fireEvent.keyDown(await canvas(), { key: "Escape" });
    expect(picked()).toEqual([]);
    expect(onLeave).toHaveBeenCalledTimes(1);
  });

  it("puts the editor under the map below 640 px", async () => {
    const told: (() => void)[] = [];
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(tell: () => void) {
          told.push(tell);
        }
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    stubStageSize(400, 300, [640, 700]);
    const drawn: number[] = [];
    const drawing = {
      drawImage: (_art: unknown, _x: number, y: number, _w: number, h: number) => drawn.push(y, h),
    };
    const context = new Proxy(drawing as object, {
      get: (known, name) => Reflect.get(known, name) ?? (() => {}),
    });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as unknown as null);
    openMap();
    const editor = (await row(/MOSS WARDEN/)).closest("aside") as HTMLElement;
    const body = editor.parentElement as HTMLElement;
    const placed = () => [
      body.dataset.editor,
      ...["x", "y", "w", "h"].map((side) => body.style.getPropertyValue(`--crt-editor-${side}`)),
    ];
    expect(placed()).toEqual(["beside", "312px", "0px", "328px", "700px"]);
    const resize = (width: number, height: number) => {
      stubStageSize(400, 300, [width, height]);
      for (const tell of told) act(tell);
    };
    drawn.length = 0;
    resize(639, 700);
    expect(placed()).toEqual(["under", "0px", "315px", "639px", "385px"]);
    // The map is in its new place before any frame passes, at 2x in the middle of 315 px.
    expect([Math.round((drawn.at(-2) ?? 0) / 2), drawn.at(-1)]).toEqual([15, 256]);
    // Closed for a moment, it stays as it was.
    resize(0, 0);
    expect(placed()).toEqual(["under", "0px", "315px", "639px", "385px"]);
  });

  const viewerItself = () => screen.getByRole("region", { name: "Map viewer" });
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
    await waitFor(() => expect(rows(/MOSS WARDEN/)).toEqual([]));
    expect(pressEscape(await row(/Person 3/))).toBe(true);
    expect(pressEscape(await canvas())).toBe(true);
    showVersion(2);
    await screen.findByText(/the list is damaged/);
    expect(pressEscape(await canvas())).toBe(true);
    showVersion(3);
    await waitFor(() => expect(picked()).toEqual(["MOSS WARDEN"]));
  });
});

describe("Reaching the map with the keyboard", () => {
  const viewerItself = () => screen.getByRole("region", { name: "Map viewer" });
  const focusOn = (name: RegExp) => {
    const found = onMap().find(({ says }) => name.test(says ?? ""))?.button as HTMLElement;
    act(() => found.focus());
    return found;
  };

  it("picks with a button on the map, and stays there until you go back to the list", async () => {
    const { store } = openMap();
    await row(/MOSS WARDEN/);
    expect(onMap().map(({ says }) => says)).toEqual([
      "Sign, 5 across, 2 down",
      "Keeper of the Lower Lantern Stair, 8 across, 3 down",
      "Person 3, 8 across, 3 down",
      "MOSS WARDEN, 2 across, 4 down",
      "Door, 5 across, 7 down",
    ]);
    const second = focusOn(/^Person 3/);
    const before = store.getSnapshot().camera;
    fireEvent.click(second);
    expect(picked()).toEqual(["Person 3"]);
    expect(second.getAttribute("aria-pressed")).toBe("true");
    expect([document.activeElement, store.getSnapshot().camera]).toEqual([second, before]);
    expect(fireEvent.keyDown(second, { key: "Escape" })).toBe(false);
    expect(picked()).toEqual([]);
    expect(document.activeElement).toBe(await row(/^Person 3/));
  });

  it("skips the marks to the list, or to whoever is picked", async () => {
    openMap();
    const first = await row(/MOSS WARDEN/);
    const skip = screen.getByRole("button", { name: "Skip to the list" });
    // Before the map itself, so nothing on it has to be passed first.
    expect(skip.compareDocumentPosition(await canvas())).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    fireEvent.click(skip);
    expect(document.activeElement).toBe(first);
    fireEvent.click(await row(/^Door/));
    skip.focus();
    expect(skip.textContent).toBe("Skip to the editor");
    fireEvent.click(skip);
    expect(document.activeElement).toBe(wayBack());
  });

  it("clears the pick with Escape on either way past the map, before it closes the panel", async () => {
    openMap();
    await row(/MOSS WARDEN/);
    for (const name of ["Skip to the list", "Skip to the map"]) {
      const skip = screen.getByRole("button", { name });
      fireEvent.click(await row(/MOSS WARDEN/));
      expect(fireEvent.keyDown(skip, { key: "Escape" })).toBe(false);
      expect(picked()).toEqual([]);
      expect(fireEvent.keyDown(skip, { key: "Escape" })).toBe(true);
    }
  });

  it("skips the marks on the way back from the list too", async () => {
    openMap();
    const first = await row(/MOSS WARDEN/);
    const back = screen.getByRole("button", { name: "Skip to the map" });
    const last = onMap().at(-1)?.button as HTMLElement;
    expect(last.compareDocumentPosition(back)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(back.compareDocumentPosition(first)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    fireEvent.click(back);
    expect(document.activeElement).toBe(await canvas());
  });

  const without = (...gone: string[]) =>
    lower({ marks: lower({}).marks.filter((mark) => !gone.includes(mark.name)) });
  it.each([
    ["the one now in its place", /^MOSS/, without("MOSS WARDEN"), /^Door/],
    ["the last one when it was last", /^Door/, without("Door"), /^MOSS/],
    ["the viewer when nobody is left", /^MOSS/, lower({ marks: [] }), null],
    ["the viewer when the marks can't be read", /^MOSS/, null, null],
  ])("moves focus from a mark that is gone to %s", async (_where, from, look, to) => {
    const { showVersion } = openMap((name, params, usual) =>
      name === "map_look" && params.rev === 1 ? lookReply(1, look) : usual(),
    );
    await row(/MOSS WARDEN/);
    const gone = focusOn(from);
    showVersion(1);
    await waitFor(() => expect(gone.isConnected).toBe(false));
    const next = onMap().find(({ says }) => to?.test(says ?? ""))?.button;
    expect(document.activeElement).toBe(to ? next : viewerItself());
  });
});

describe("Sprites", () => {
  it("reads them from the version that is shown, not one still on its way", async () => {
    const looks = { set: "walkers", id: 4, label: "Porter", field: "look" };
    const marks = lower({}).marks.map((m, i) => (i === 0 ? { ...m, picture: looks } : m));
    let arrive = () => {};
    const { showVersion, pictures } = openMap((name, params, usual) => {
      if (name !== "map_look") return usual();
      if (params.rev === 0) return lookReply(0, lower({ marks }));
      return new Promise((resolve) => {
        arrive = () => resolve(lookReply(1, lower({ marks })));
      });
    });
    const asked = () => pictures.mock.calls.map(([{ rev, set, ids }]) => [rev, set, ids]);
    await waitFor(() => expect(asked()).toEqual([[0, "walkers", [4]]]));
    showVersion(1);
    await act(() => new Promise((done) => setTimeout(done, 0)));
    expect(asked()).toHaveLength(1);
    await act(async () => arrive());
    await waitFor(() => expect(asked().at(-1)).toEqual([1, "walkers", [4]]));
    expect(asked()).toHaveLength(2);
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

describe("Flying to the editor", () => {
  let motion: ReturnType<typeof stubMotion>;
  beforeEach(() => {
    stubDrawing();
    motion = stubMotion();
  });
  afterEach(() => {
    motion.restore();
    delete document.documentElement.dataset.motion;
  });
  const picture = { set: "crew", id: 1, label: "Porter", field: null };
  const pictured =
    (answer: Answer = (_name, _params, usual) => usual()): Answer =>
    async (name, params, usual) => {
      const reply = (await answer(name, params, usual)) as { look: MapLook };
      if (name !== "map_look") return reply;
      const marks = reply.look.marks.map((mark) =>
        mark.kind === "person" ? { ...mark, picture } : mark,
      );
      return { ...reply, look: { ...reply.look, marks } };
    };
  const flying = () => [...document.querySelectorAll<HTMLElement>(".crt-map-flying")];
  /** Everyone's sprite is one dot. It is read once the list is there. */
  async function openRead(answer?: Answer, store = createMapStore()) {
    const opened = openMap(pictured(answer), store);
    await row(/MOSS WARDEN/);
    await act(() => new Promise((done) => setTimeout(done, 0)));
    return opened;
  }
  const mark = (name: string) => {
    const found = onMap().find(({ says }) => says?.startsWith(name));
    if (!found) throw new Error(`no ${name} on the map`);
    return found.button;
  };

  it("sends a copy of whoever is picked from where they stand, however they are picked", async () => {
    const { store } = await openRead();
    const ways = {
      map: async () => clickSquare(await canvas(), 2, 4),
      list: async () => fireEvent.click(await row(/MOSS WARDEN/)),
      keyboard: () => fireEvent.click(mark("MOSS WARDEN")),
    };
    for (const [way, go] of Object.entries(ways)) {
      await go();
      expect([way, picked(), flying().length]).toEqual([way, ["MOSS WARDEN"], 1]);
      const [copy] = flying();
      // On the bottom of square 2, 4 at 2x, one dot of 2 by 2 in its middle.
      expect(copy?.style).toMatchObject({
        left: "88px",
        top: "180px",
        width: "2px",
        height: "2px",
      });
      expect([copy?.inert, copy?.getAttribute("aria-hidden")]).toEqual([true, "true"]);
      expect(document.activeElement).not.toBe(copy);
      await act(async () => motion.running(copy)[0]?.finish());
      expect([way, flying()]).toEqual([way, []]);
      act(() => store.dispatch({ type: "clearPick" }));
    }
  });

  it("leaves no flying copy behind when the pick changes halfway", async () => {
    const { showVersion } = await openRead((name, params, usual) =>
      name === "map_look" && params.rev === 1 ? lookReply(1, without("MOSS WARDEN")) : usual(),
    );
    fireEvent.click(await row(/MOSS WARDEN/));
    const [first] = flying();
    fireEvent.click(mark("Person 3"));
    expect([first?.isConnected, flying().length]).toEqual([false, 1]);
    // The end of the first one, which comes late, takes nothing else with it.
    fireEvent.click(wayBack());
    expect(flying()).toEqual([]);
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(flying()).toHaveLength(1);
    // Gone from the map halfway.
    showVersion(1);
    await waitFor(() => expect(picked()).toEqual([]));
    expect(flying()).toEqual([]);
  });

  it("leaves none behind when the panel closes or the map goes", async () => {
    const { store } = await openRead();
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(flying()).toHaveLength(1);
    act(() => store.dispatch({ type: "openMap", mapId: "hold" }));
    expect(flying()).toEqual([]);
    await canvas("Hold");
    cleanup();
    await openRead(undefined, store);
    act(() => store.dispatch({ type: "openMap", mapId: "lower" }));
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(flying()).toHaveLength(1);
    // Only hidden, as a panel is that another tool takes the place of.
    stubStageSize(0, 0);
    act(() => motion.layout());
    cleanup();
    expect(flying()).toEqual([]);
    // Someone who was picked before is not picked again by coming back.
    stubStageSize(400, 300);
    openMap(pictured(), store);
    await screen.findByRole("heading", { name: "MOSS WARDEN" });
    await act(() => new Promise((done) => setTimeout(done, 0)));
    expect(flying()).toEqual([]);
  });

  it.each(["reduced motion", "no sprite", "out of view", "a door"])(
    "sends nobody with %s",
    async (why) => {
      const { store, pictures } = openMap(pictured());
      if (why === "no sprite") pictures.mockImplementation(async () => pictureReply([0]));
      if (why === "reduced motion") document.documentElement.dataset.motion = "reduced";
      await row(/MOSS WARDEN/);
      await act(() => new Promise((done) => setTimeout(done, 0)));
      if (why === "out of view") {
        for (let i = 0; i < 8; i++)
          fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
        const map = await canvas();
        for (let i = 0; i < 9; i++) fireEvent.keyDown(map, { key: "ArrowRight", shiftKey: true });
        await act(() => new Promise((done) => setTimeout(done, 1500)));
      }
      fireEvent.click(await row(why === "a door" ? /^Door/ : /MOSS WARDEN/));
      expect(store.getSnapshot().pick).not.toBeNull();
      expect(flying()).toEqual([]);
    },
  );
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

  it("zooms in half steps between two ends, and goes back to the whole map", async () => {
    const { store } = openMap();
    const map = await canvas();
    const press = (name: string, times = 1) => {
      for (let i = 0; i < times; i++) fireEvent.click(screen.getByRole("button", { name }));
    };
    const whole = () => screen.getByRole("button", { name: "Whole map" });
    expect(screen.getByText(/ 2x$/)).toBeTruthy();
    expect(whole().getAttribute("aria-pressed")).toBe("true");
    press("Zoom in");
    expect(screen.getByText(/ 2.5x$/)).toBeTruthy();
    expect(whole().getAttribute("aria-pressed")).toBe("false");
    press("Zoom in", 9);
    expect(store.getSnapshot().camera?.zoom).toBe(6);
    expect(isOff("Zoom in")).toBe(true);
    press("Zoom out", 14);
    expect(store.getSnapshot().camera?.zoom).toBe(0.5);
    expect(isOff("Zoom out")).toBe(true);
    press("Whole map");
    expect(store.getSnapshot()).toMatchObject({ follow: "whole", camera: { zoom: 2 } });
    press("Whole map");
    expect(store.getSnapshot()).toMatchObject({ follow: "free", camera: { zoom: 2 } });
    expect([map.width, map.height]).toEqual([400, 300]);
  });

  it("says which of Whole map and Follow change is on", async () => {
    const { store, showVersion } = openMap((name, params, usual) =>
      name === "map_look" && params.rev === 1 ? lookReply(1, without("MOSS WARDEN")) : usual(),
    );
    const buttons = ["Whole map", "Follow change"].map((name) =>
      screen.getByRole("button", { name }),
    );
    const follow = buttons[1] as HTMLElement;
    const on = () => buttons.map((button) => button.getAttribute("aria-pressed") === "true");
    const why = () => [isOff("Follow change"), follow.getAttribute("aria-description")];
    await canvas();
    // With nobody picked it is off, says why, and does nothing.
    fireEvent.click(follow);
    expect([on(), why()]).toEqual([
      [true, false],
      [true, "Pick someone first"],
    ]);
    fireEvent.click(await row(/MOSS WARDEN/));
    expect(why()).toEqual([false, null]);
    fireEvent.click(follow);
    expect(on()).toEqual([false, true]);
    fireEvent.click(screen.getByRole("button", { name: "Zoom out" }));
    expect(on()).toEqual([false, false]);
    fireEvent.click(follow);
    fireEvent.click(buttons[0] as HTMLElement);
    expect(on()).toEqual([true, false]);
    fireEvent.click(follow);
    fireEvent.click(follow);
    expect(on()).toEqual([false, false]);
    fireEvent.click(follow);
    fireEvent.click(wayBack());
    expect([on(), why()[0]]).toEqual([[false, false], true]);
    // Picked, but gone from a new version.
    fireEvent.click(await row(/MOSS WARDEN/));
    fireEvent.click(follow);
    expect(on()).toEqual([false, true]);
    showVersion(1);
    await waitFor(() => expect(why()[0]).toBe(true));
    expect([store.getSnapshot().pick === null, on()]).toEqual([false, [false, false]]);
  });

  it("says when a large map is whole, and that it can't zoom out further", async () => {
    // Lower Stair is 192 of its own pixels across.
    stubStageSize(80, 60);
    openMap();
    await canvas();
    const button = (name: string) => screen.getByRole("button", { name });
    const isWhole = () => button("Whole map").getAttribute("aria-pressed") === "true";
    expect(screen.getByText(/ 0.42x$/)).toBeTruthy();
    expect([isWhole(), isOff("Zoom out")]).toEqual([true, true]);
    fireEvent.click(button("Whole map"));
    expect(isWhole()).toBe(true);
    fireEvent.click(button("Zoom in"));
    expect(screen.getByText(/ 0.5x$/)).toBeTruthy();
    expect([isWhole(), isOff("Zoom out")]).toEqual([false, false]);
    fireEvent.click(button("Zoom out"));
    expect(screen.getByText(/ 0.42x$/)).toBeTruthy();
    expect([isWhole(), isOff("Zoom out")]).toEqual([true, true]);
  });

  it("shows no zoom while there is no map to zoom, and keeps your view for when there is", async () => {
    const { store, showVersion } = openMap((name, params, usual) => {
      if (name === "entity_get" && params.rev === 1) throw { code: "CODEC", message: "damaged" };
      return usual();
    });
    const whole = () => screen.getByRole<HTMLButtonElement>("button", { name: "Whole map" });
    expect([whole().disabled, isOff("Zoom in"), isOff("Zoom out")]).toEqual([true, true, true]);
    await canvas();
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    fireEvent.click(whole());
    fireEvent.click(whole());
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    const mine = store.getSnapshot().camera;
    expect(mine?.zoom).toBe(2.5);
    whole().focus();
    showVersion(1);
    await screen.findByText(/This map can't be loaded/);
    expect([whole().disabled, isOff("Zoom in"), isOff("Zoom out")]).toEqual([true, true, true]);
    expect(screen.queryByText(/\dx$/)).toBeNull();
    // A disabled button would let focus fall to the page.
    expect(document.activeElement).toBe(screen.getByRole("region", { name: "Map viewer" }));
    showVersion(2);
    await canvas();
    expect(store.getSnapshot().camera).toEqual(mine);
    expect(screen.getByText(/ 2.5x$/)).toBeTruthy();
  });

  it("starts another map whole, and leaves the open one as it is when chosen again", async () => {
    const { store } = openMap();
    await canvas();
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    const mine = store.getSnapshot();
    await chooseMap("lower", "Lower Stair");
    expect(store.getSnapshot()).toEqual(mine);
    await chooseMap("hold", "Hold");
    await canvas("Hold");
    expect(store.getSnapshot()).toMatchObject({ follow: "whole", camera: { cx: 48, zoom: 4 } });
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
  /** Its zoom is only known once some map has been shown. */
  const shownVersion = () =>
    [0, 1].find((rev) => screen.queryByText(new RegExp(`^${formatVersionLabel(rev)}( · 2x)?$`)));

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
    expect((await canvas("Hold")).getAttribute("aria-label")).toContain("6 by 4 squares");
    // On Lower Stair only.
    expect(rows(/Person 3/)).toEqual([]);
  });

  it("shows no other map while the one just chosen loads", async () => {
    openMap((_name, params, usual) =>
      params.entity_id === "hold" || params.map_id === "hold" ? new Promise(() => {}) : usual(),
    );
    await row(/MOSS WARDEN/);
    await chooseMap("hold", "Hold");
    expect(screen.getByText("Loading map…")).toBeTruthy();
    expect(screen.queryByLabelText(/^Map of/)).toBeNull();
    expect(rows(/MOSS WARDEN/)).toEqual([]);
  });

  it("shows art without marks when they can't be read", async () => {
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
    expect(onMap()).toEqual([]);
    expect(screen.queryByRole("button", { name: "Skip to the list" })).toBeNull();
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

  it("can't be moved off a map whose marks can't be read", async () => {
    const { store } = openMap((name, _params, usual) => {
      if (name === "map_look") throw { code: "CODEC", message: "the list is damaged" };
      return usual();
    });
    const map = await canvas();
    await screen.findByRole("alert");
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    for (let i = 0; i < 9; i++) fireEvent.keyDown(map, { key: "ArrowUp", shiftKey: true });
    // Half of the space is 50 of the map's own pixels, so its top edge is at the top.
    expect(store.getSnapshot().camera).toMatchObject({ cy: 50, zoom: 3 });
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
    expect((await canvas()).getAttribute("aria-label")).toContain("129 by 8 squares");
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

  it("calls points.follow(current) when MapViewer updates the current map", async () => {
    const { client: fake } = createFakeStudio();
    let releaseRev1: (() => void) | null = null;
    const rev1Look = lower({
      marks: lower({}).marks.map((each) =>
        each.name === "MOSS WARDEN" ? { ...each, x: 5, y: 4 } : each,
      ),
    });
    const invokeCommand = vi.fn(async (name: string, params: Params) => {
      if (name === "map_look" && params.rev === 1) {
        await new Promise<void>((resolve) => {
          releaseRev1 = resolve;
        });
        return lookReply(1, rev1Look);
      }
      return fake.invokeCommand(name, params);
    });
    const client: StudioClient = {
      ...fake,
      invokeCommand,
      pictures: async ({ ids }) => pictureReply(ids.map(() => 1)),
    };
    const follow = vi.fn();
    const empty: readonly [] = [];
    const points = {
      get: () => empty,
      subscribe: () => () => {},
      isFull: () => false,
      focus: () => {},
      place: () => null,
      change: () => {},
      remove: () => {},
      follow,
    };
    const store = createMapStore();
    const viewer = (headRev: number) => (
      <MapViewer
        client={client}
        projectId={FAKE_PROJECT_ID}
        headRev={headRev}
        store={store}
        onSelectLinkedEntity={() => {}}
        schemas={[]}
        capabilities={[]}
        edits={{
          hasOwn: () => false,
          onSaving: () => {},
          onStay: () => {},
          onLeave: (run) => run(),
          onStep: (run) => run(),
          onBeforeCommit: (run) => run(),
          onUnsavedChange: () => {},
        }}
        onCommitted={() => {}}
        onNotify={() => {}}
        points={points}
      />
    );
    const { rerender } = render(viewer(0));
    await waitFor(() => expect(follow).toHaveBeenCalledTimes(1));
    expect(follow).toHaveBeenLastCalledWith(
      expect.objectContaining({ map: expect.objectContaining({ id: "lower" }) }),
    );
    // While rev 1 is still loading, follow must not be called with the stale rev 0 look.
    rerender(viewer(1));
    await waitFor(() => expect(releaseRev1).not.toBeNull());
    expect(follow).toHaveBeenCalledTimes(1);
    act(() => releaseRev1?.());
    await waitFor(() => expect(follow).toHaveBeenCalledTimes(2));
    expect(follow).toHaveBeenLastCalledWith(rev1Look);
  });
});
