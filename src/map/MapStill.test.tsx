// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { PreviewRecord } from "../outcome/model";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { MapStill } from "./MapStill";

/** Where each frame has its outlines, one list for each time a canvas was drawn. */
let frames: string[][] = [];
let density = 1;
let turnDensity: (() => void)[] = [];

beforeEach(() => {
  [frames, density, turnDensity] = [[], 1, []];
  let dash: number[] = [];
  const known: Record<string | symbol, unknown> = {
    clearRect: () => frames.push([]),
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
  vi.stubGlobal("matchMedia", () => ({
    addEventListener: (_: string, changed: () => void) => turnDensity.push(changed),
    removeEventListener: () => {},
  }));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Moves MOSS WARDEN, who stands on 2 across and 4 down. */
async function start(fail: readonly string[] = []) {
  const studio = createFakeStudio();
  const reads: string[] = [];
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) => {
      reads.push(name);
      if (fail.includes(name)) throw { code: "INTERNAL", message: "no" };
      return studio.client.invokeCommand(name, params);
    },
  };
  const moved = async (x: number, id = "lower:1") => {
    const edits = [{ schema_id: "people", entity_id: id, fields: { x: { kind: "u8", value: x } } }];
    const asked = { project_id: FAKE_PROJECT_ID, rev: 0, edits };
    const { records } = (await studio.client.invokeCommand("change_preview", asked)) as {
      records: PreviewRecord[];
    };
    return records.map((record) => ({ ...record, edits: edits[0]?.fields ?? {} })) as never;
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
  return { still, moved, reads };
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
    rerender(still([...(records as PreviewRecord[])], { onOpen: undefined }));
    expect(frames.length).toBe(before);
    rerender(still(await moved(9), { onOpen: undefined }));
    expect(frames.at(-1)).not.toEqual(first);
    await rest();
    const drawn = frames.length;
    await rest();
    expect([frames.length, frame.mock.calls.length]).toEqual([drawn, 0]);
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
    vi.stubGlobal("devicePixelRatio", 2);
    for (const changed of turnDensity.splice(0)) changed();
    expect([canvas?.width, canvas?.height]).toEqual([320, 192]);
  });
});
