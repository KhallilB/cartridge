// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

/** Every dashed box in each frame, by its middle on the canvas. */
let frames: { readonly x: number; readonly y: number }[][] = [];

beforeEach(() => {
  frames = [];
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  let dash: number[] = [];
  let light = false;
  const known: Record<string | symbol, unknown> = {
    clearRect: () => frames.push([]),
    setLineDash: (next: number[]) => {
      dash = next;
    },
    set strokeStyle(colour: string) {
      light = colour === "white";
    },
    strokeRect: (x: number, y: number, w: number, h: number) => {
      if (dash.length > 0 && light) frames.at(-1)?.push({ x: x + w / 2, y: y + h / 2 });
    },
  };
  const other = () => ({ addColorStop: () => {} });
  const drawing = new Proxy(known, { get: (kept, name) => kept[name] ?? other });
  const plain = new Proxy({}, { get: () => other });
  const contextOf = function (this: HTMLCanvasElement, kind: string) {
    if (kind !== "2d") return null;
    return this.matches(".crt-map-canvas") ? drawing : plain;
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
type Fields = Record<string, number | number[]>;
type Edit = readonly [id: string, fields: Fields, schema?: string];
const SAVES = /propose$|^changes_/;

const wire = (fields: Fields) =>
  Object.fromEntries(
    Object.entries(fields).map(([name, value]) => [
      name,
      { kind: Array.isArray(value) ? "bytes" : "u8", value },
    ]),
  );

/** The made-up game with a map open. */
async function start(answer: Answer = (_n, _p, usual) => usual()) {
  const capabilities = ["map_view", "entity_read", "entity_edit", "byte_diff"].map((kind) => ({
    ...{ kind, available: true, reason: null },
  }));
  const studio = createFakeStudio({ capabilities: capabilities as never });
  const sent: [string, Params][] = [];
  /** Holds the turn of the next message until it is told how that ends. */
  let turn: { done: () => void; fail: (why: unknown) => void } | null = null;
  const { agent } = studio.client;
  const client: StudioClient = {
    ...studio.client,
    ...(agent && {
      agent: {
        ...agent,
        sendMessage: () =>
          new Promise((resolve, fail) => {
            turn = { done: () => resolve({ turn_id: "t", content: "", tool_calls: 0 }), fail };
          }),
      },
    }),
    invokeCommand: async (name, params) => {
      if (SAVES.test(name)) sent.push([name, params]);
      return answer(name, params, () => studio.client.invokeCommand(name, params));
    },
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  fireEvent.click(rail("Map"));
  await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
  /** Sent past the app, as an agent does it. */
  const invoke = async (name: string, params: Params) => {
    const all = { project_id: FAKE_PROJECT_ID, expected_revision: studio.headRev(), ...params };
    return (await studio.client.invokeCommand(name, all)) as { id: string };
  };
  const propose = (...edits: readonly Edit[]) =>
    invoke("entity_batch_propose", {
      edits: edits.map(([entity_id, fields, schema_id = "people"]) => ({
        ...{ schema_id, entity_id, fields: wire(fields) },
      })),
    });
  const suggest = async (...edits: readonly Edit[]) => {
    let made = { id: "" };
    await act(async () => {
      made = await propose(...edits);
    });
    await rest();
    return made.id;
  };
  /** One after another, in the order the runtime tells of them. */
  const replace = async (older: string, ...edits: readonly Edit[]) => {
    let made = { id: "" };
    await act(async () => {
      made = await propose(...edits);
      await invoke("changes_reject", { proposal_id: older, reason: `replaced_by:${made.id}` });
    });
    await rest();
    return made.id;
  };
  const settle = async (how: "commit" | "reject", proposal_id: string) => {
    await act(async () => void (await invoke(`changes_${how}`, { proposal_id, reason: "No" })));
    await rest();
  };
  /** Sends a message, whose turn goes on until its answer is called. */
  const send = async (text = "One square left") => {
    turn = null;
    const box = screen.getByLabelText("Message");
    fireEvent.change(box, { target: { value: text } });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(turn).not.toBeNull());
    return async (why?: unknown) => {
      await act(async () => (why === undefined ? turn?.done() : turn?.fail(why)));
      await rest();
    };
  };
  const stored = async (id: string) =>
    ((await studio.client.invokeCommand("proposal_list", {})) as { id: string; status: string }[])
      .filter((p) => p.id === id)
      .map((p) => p.status)[0];
  return { ...studio, sent, suggest, replace, settle, send, stored };
}

const rest = (ms = 60) => act(() => new Promise((done) => setTimeout(done, ms)));
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const chat = () => within(screen.getByRole("main", { name: "Agent chat" }));
const review = () => screen.queryByRole("region", { name: "Review" });
const inReview = () => within(review() as HTMLElement);
const button = (name: string | RegExp, place = inReview()) =>
  place.getByRole<HTMLButtonElement>("button", { name });
const press = async (name: string | RegExp, place = inReview()) => {
  await waitFor(() => expect(button(name, place).disabled).toBe(false));
  act(() => button(name, place).focus());
  fireEvent.click(button(name, place));
  await rest();
};
const box = (name: string, place = inReview()) =>
  place.getByRole<HTMLInputElement>("textbox", { name });
const type = async (name: string, value: string, place = inReview()) => {
  await waitFor(() => box(name, place));
  act(() => box(name, place).focus());
  fireEvent.change(box(name, place), { target: { value } });
  await rest();
};
const lines = () =>
  [...document.querySelectorAll(".crt-chat-aside")]
    .map((el) => el.textContent)
    .filter((text) => text !== "Working…");

describe("A replaced suggestion that you changed", () => {
  it("goes on waiting beside the newer one, wherever you changed it", async () => {
    const { suggest, replace, sent, stored, headRev } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await waitFor(() => box("Across", chat()));
    await type("Across", "6", chat());
    const newer = await replace(older, ["lower:1", { x: 5 }]);
    const cards = () => chat().getAllByRole("article");
    await waitFor(() => expect(cards()).toHaveLength(2));
    const own = within(cards()[0] as HTMLElement);
    expect(box("Across", own).value).toBe("6");
    expect(own.getByText("A newer suggestion is ready.").parentElement?.textContent).toMatch(
      /Approving this one rejects it\.$/,
    );
    await press("Approve with edits", own);
    await waitFor(() => expect(headRev()).toBe(1));
    await waitFor(() =>
      expect(lines()).toEqual([
        "Suggestion for People lower:1 approved with your edits",
        "Suggestion for People lower:1 not used, as you kept the older one",
      ]),
    );
    expect(sent.map(([name]) => name)).toEqual([
      "entity_propose",
      "changes_commit",
      "changes_reject",
    ]);
    expect(sent[0]?.[1].fields).toEqual(wire({ x: 6 }));
    expect(await stored(newer)).toBe("rejected");
  });

  it("keeps half-typed text too, and is gone once you reject it", async () => {
    const { suggest, replace, sent, stored } = await start();
    const older = await suggest(["lower:1", { badge: [3, 4] }]);
    await waitFor(() => box("Badge", chat()));
    await type("Badge", "0", chat());
    const newer = await replace(older, ["lower:1", { badge: [5, 6] }]);
    const own = within(chat().getAllByRole("article")[0] as HTMLElement);
    expect(box("Badge", own).value).toBe("0");
    await press("Reject", own);
    await waitFor(() => expect(lines()).toEqual(["Replaced by a newer suggestion"]));
    expect(sent).toEqual([]);
    expect(await stored(newer)).toBe("pending");
  });

  it("is replaced as before when you changed nothing", async () => {
    const { suggest, replace } = await start();
    await replace(await suggest(["lower:1", { x: 4 }]), ["lower:1", { x: 5 }]);
    await waitFor(() => expect(lines()).toEqual(["Replaced by a newer suggestion"]));
    expect(chat().getAllByRole("article")).toHaveLength(1);
  });

  /** Picks the warden, and changes the suggestion for them on its card, which the chip then says. */
  const change = async (value: string) => {
    if (mark("MOSS WARDEN").getAttribute("aria-pressed") !== "true")
      fireEvent.click(mark("MOSS WARDEN"));
    await type("Across", value, chat());
    await waitFor(() => expect(chip()).toContain(`Across ${value}`));
  };
  const chip = () => document.querySelector(".crt-chat-picked")?.textContent;
  const cards = () => chat().getAllByRole("article").length;
  const isReplaced = () =>
    waitFor(() => expect([cards(), lines()]).toEqual([1, ["Replaced by a newer suggestion"]]));

  it("is replaced as before once a message told of every change", async () => {
    const { suggest, replace, send } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await change("6");
    const end = await send();
    // The agent answers while its turn still goes on.
    await replace(older, ["lower:1", { x: 5 }]);
    await isReplaced();
    await end();
    await isReplaced();
  });

  it("goes on waiting when you changed it again while the agent worked", async () => {
    const { suggest, replace, send } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await change("6");
    const end = await send();
    await change("7");
    await replace(older, ["lower:1", { x: 5 }]);
    await end();
    expect([cards(), lines()]).toEqual([2, []]);
    expect(chat().getAllByRole<HTMLInputElement>("textbox", { name: "Across" })[0]?.value).toBe(
      "7",
    );
  });

  it("forgets the copy when sending fails", async () => {
    for (const code of ["AGENT_UNREACHABLE", "TURN_CANCELLED"]) {
      const { suggest, replace, send } = await start();
      const older = await suggest(["lower:1", { x: 4 }]);
      await change("6");
      await (await send())({ code, message: "No answer" });
      await replace(older, ["lower:1", { x: 5 }]);
      await waitFor(() => expect([cards(), lines()]).toEqual([2, []]));
      cleanup();
    }
  });

  it("tells the agent of its changes also while a newer one waits", async () => {
    const { suggest, replace, send } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await change("6");
    const newer = await replace(older, ["lower:1", { x: 5 }]);
    expect(chip()).toContain("Across 6");
    await (await send())();
    expect(screen.queryByRole("alert")).toBeNull();
    // It was told of these, so the next one takes the place of both.
    await replace(newer, ["lower:1", { x: 6 }]);
    expect([cards(), lines()]).toEqual([1, Array(2).fill("Replaced by a newer suggestion")]);
  });
});
