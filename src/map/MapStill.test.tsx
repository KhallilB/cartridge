// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { PreviewRecord } from "../outcome/model";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { MapStill } from "./MapStill";
import { readMapOnce } from "./useMapLook";

/** Where each frame has its outlines, one list for each time a canvas was drawn. */
let frames: string[][] = [];
/** What was copied onto a canvas since this was emptied. */
let copied: unknown[] = [];
let density = 1;
/** Only the picture's own. Its button watches other queries. */
let turnDensity: (() => void)[] = [];

beforeEach(() => {
  [frames, density, turnDensity] = [[], 1, []];
  let dash: number[] = [];
  const known: Record<string | symbol, unknown> = {
    clearRect: () => frames.push([]),
    drawImage: (from: unknown) => copied.push(from),
    setLineDash: (next: number[]) => {
      dash = next;
    },
    strokeRect: (x: number, y: number) => {
      if (dash.length > 0) frames.at(-1)?.push(`${Math.round(x)},${Math.round(y)}`);
    },
  };
  const drawing = new Proxy(known, {
    get: (kept, name) => kept[name] ?? (() => ({ addColorStop: () => {} })),
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(((kind: string) =>
    kind === "2d" ? drawing : null) as never);
  vi.stubGlobal("devicePixelRatio", density);
  vi.stubGlobal("matchMedia", (query: string) => ({
    addEventListener: (_: string, changed: () => void) => {
      if (query.includes("resolution")) turnDensity.push(changed);
    },
    removeEventListener: () => {},
  }));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Moves MOSS WARDEN, who stands on 2 across and 4 down. */
async function start(
  fail: readonly string[] = [],
  change = (_name: string, found: unknown) => found,
) {
  const studio = createFakeStudio();
  const reads: string[] = [];
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) => {
      reads.push(name);
      if (fail.includes(name)) throw { code: "INTERNAL", message: "no" };
      return change(name, await studio.client.invokeCommand(name, params));
    },
  };
  const moved = async (x: number, id = "lower:1") => {
    const edits = [{ schema_id: "people", entity_id: id, fields: { x: { kind: "u8", value: x } } }];
    const asked = { project_id: FAKE_PROJECT_ID, rev: 0, edits };
    const { records } = (await studio.client.invokeCommand("change_preview", asked)) as {
      records: PreviewRecord[];
    };
    return records.map((record) => ({
      ...record,
      edits: edits[0]?.fields ?? {},
    })) as PreviewRecord[];
  };
  const still = (records: readonly PreviewRecord[], more: object = {}) => (
    <MapStill
      source={{ client, projectId: FAKE_PROJECT_ID, rev: 0 }}
      map={{ schema_id: "maps", id: "lower", name: "Lower Stair" }}
      records={records}
      label="MOSS WARDEN goes somewhere."
      onOpen={() => {}}
      {...more}
    />
  );
  return { client, still, moved, reads };
}
const rest = () => act(() => new Promise((done) => setTimeout(done, 20)));

describe("A still picture of a map", () => {
  it("draws where someone goes, and again when that is adjusted, without a frame loop", async () => {
    const frame = vi.spyOn(window, "requestAnimationFrame");
    const { still, moved } = await start();
    // Its button moves by itself, which is no part of the picture.
    const records = await moved(4);
    const { rerender } = render(still(records, { onOpen: undefined }));
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
    const [first, before] = [frames.at(-1), frames.length];
    // The card is drawn again for many reasons that change nothing here.
    rerender(still([...records], { onOpen: undefined }));
    await rest();
    expect(frames.length).toBe(before);
    rerender(still(await moved(9), { onOpen: undefined }));
    await waitFor(() => expect(frames.at(-1)).not.toEqual(first));
    await rest();
    const drawn = frames.length;
    await rest();
    expect([frames.length, frame.mock.calls.length]).toEqual([drawn, 0]);
  });

  it("stays drawn once it can't be opened any more", async () => {
    const { client, still, moved, reads } = await start();
    const records = await moved(4);
    const { container, rerender } = render(still(records));
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
    const old = container.querySelector("canvas");
    // Its map is gone from memory, and may be slow to read or can't be read any more.
    for (const i of [1, 2, 3, 4, 5, 6, 7, 8]) readMapOnce(client, FAKE_PROJECT_ID, `m${i}`, 0);
    await rest();
    const asked = reads.length;
    copied = [];
    rerender(still(records, { onOpen: undefined }));
    expect(screen.queryByRole("button")).toBeNull();
    const now = container.querySelector("canvas");
    expect(now).not.toBe(old);
    expect([now?.width, now?.height, copied]).toEqual([160, 96, [old]]);
    await rest();
    expect(reads).toHaveLength(asked);
  });

  it("isn't drawn again for pictures it already has", async () => {
    // jsdom has none, and without it no picture can be read.
    vi.stubGlobal(
      "ImageData",
      class {
        constructor(
          readonly data: Uint8ClampedArray,
          readonly width: number,
          readonly height: number,
        ) {}
      },
    );
    const { still, moved } = await start([], (name, found) => {
      if (name !== "map_look") return found;
      const { look, ...more } = found as { look: { marks: object[] } };
      const picture = { set: "looks", id: 1, label: "Porter", field: null };
      const marks = look.marks.map((mark) => ({ ...mark, picture }));
      return { ...more, look: { ...look, marks } };
    });
    const records = await moved(4);
    copied = [];
    const { rerender } = render(still(records));
    // The map is drawn before its pictures are read. Each of those is one dot wide.
    const isIn = (from: unknown) => (from as HTMLCanvasElement).width === 1;
    await waitFor(() => expect(copied.some(isIn)).toBe(true));
    const drawn = frames.length;
    rerender(still(records));
    await rest();
    expect(frames.length).toBe(drawn);
  });

  it("keeps the eight maps that were used last", async () => {
    const { client, reads } = await start();
    const read = (i: number) => {
      const { art, look } = readMapOnce(client, FAKE_PROJECT_ID, `m${i}`, 0);
      return Promise.allSettled([art, look]);
    };
    // Only what was asked counts, so none of them has to be a map.
    for (const i of [1, 2, 3, 4, 5, 6, 7, 8, 1, 9]) void read(i);
    expect(reads).toHaveLength(18);
    void read(1);
    expect(reads).toHaveLength(18);
    await read(2);
    expect(reads).toHaveLength(20);
    await rest();
  });

  it("isn't drawn again when only someone on another map changes", async () => {
    const { still, moved } = await start();
    const [moss, hold] = [await moved(4), await moved(4, "hold:1")];
    const { rerender } = render(still([...moss, ...hold]));
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
    await rest();
    const drawn = frames.length;
    // A preview answers with everyone anew.
    rerender(still([...(await moved(4)), ...(await moved(2, "hold:1"))]));
    await rest();
    expect(frames).toHaveLength(drawn);
  });

  it("doesn't hold on to the map, and reads it again when that is needed", async () => {
    const { client, still, moved, reads } = await start();
    const { rerender } = render(still(await moved(4)));
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
    const first = frames.at(-1);
    for (const i of [1, 2, 3, 4, 5, 6, 7, 8]) readMapOnce(client, FAKE_PROJECT_ID, `m${i}`, 0);
    await rest();
    const asked = reads.length;
    rerender(still(await moved(9)));
    await waitFor(() => expect(frames.at(-1)).not.toEqual(first));
    await rest();
    expect(reads.slice(asked)).toEqual(["entity_get", "map_look"]);
  });

  it("reads each map once for a version, however many cards show it", async () => {
    const { still, moved, reads } = await start();
    const records = await moved(4);
    render([1, 2, 3].map((i) => <div key={i}>{still(records)}</div>));
    await rest();
    render(still(await moved(5)));
    await rest();
    expect(screen.getAllByRole("button")).toHaveLength(4);
    expect(reads).toEqual(["entity_get", "map_look"]);
  });

  it("goes away when the map can't be drawn, and is read again for the next card", async () => {
    const { still, moved, reads } = await start(["entity_get"]);
    const { container } = render(still(await moved(4)));
    await waitFor(() => expect(container.innerHTML).toBe(""));
    render(still(await moved(4)));
    await rest();
    expect(reads.filter((name) => name === "entity_get")).toHaveLength(2);
  });

  it("still shows where someone goes when who is on the map can't be read", async () => {
    const { still, moved } = await start(["map_look"]);
    render(still(await moved(4)));
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
  });

  it("reads and draws nothing before it is on screen", async () => {
    const all: ((seen: object[]) => void)[] = [];
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(seen: (typeof all)[number]) {
          all.push(seen);
        }
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    const { still, moved, reads } = await start();
    render(still(await moved(4)));
    await rest();
    expect([reads, frames]).toEqual([[], []]);
    act(() => {
      for (const show of all) show([{ isIntersecting: true }]);
    });
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
  });

  it("is drawn again on a screen of another density", async () => {
    const { still, moved } = await start();
    const { container } = render(still(await moved(4)));
    await waitFor(() => expect(frames.at(-1)?.length).toBeGreaterThan(0));
    const canvas = container.querySelector("canvas");
    expect(canvas?.width).toBe(160);
    // It is drawn before it watches the screen.
    await waitFor(() => expect(turnDensity).not.toHaveLength(0));
    vi.stubGlobal("devicePixelRatio", 2);
    for (const changed of turnDensity.splice(0)) changed();
    await waitFor(() => expect([canvas?.width, canvas?.height]).toEqual([320, 192]));
  });
});
