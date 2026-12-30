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

const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
const open = async () => {
  await waitFor(() => button("Show on map", chat()));
  await press("Show on map", chat());
  await waitFor(() => box("Across"));
  await rest();
};
const onPage = () => document.activeElement === document.body;
const ready = () => review() && inReview().queryByText("A newer suggestion is ready.");
/** What was sent to save or settle something, with the reason and what it is about. */
const steps = (sent: readonly [string, Params][]) =>
  sent.map(([name, { proposal_id, reason }]) => (reason ? [name, proposal_id, reason] : name));
/** The squares with an outline in a frame, to a tenth. */
const outlined = (frame = frames.at(-1) ?? []) => {
  const { transform } = (document.querySelector(".crt-map-marks") as HTMLElement).style;
  const [x = 0, y = 0, zoom = 1] = transform.match(/-?[\d.]+/g)?.map(Number) ?? [];
  const inSquares = (at: number, from: number) =>
    Math.round(((at - from) / zoom / 16 - 0.5) * 10) / 10;
  return frame.map((at) => `${inSquares(at.x, x)},${inSquares(at.y, y)}`).sort();
};
const middleOf = (x: number, y: number) => {
  const { transform } = (document.querySelector(".crt-map-marks") as HTMLElement).style;
  const [left = 0, top = 0, zoom = 1] = transform.match(/-?[\d.]+/g)?.map(Number) ?? [];
  return { clientX: left + (x + 0.5) * zoom * 16, clientY: top + (y + 0.5) * zoom * 16 };
};
const isAt = (...squares: string[]) => waitFor(() => expect(outlined()).toEqual(squares));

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

  it("brings back edits on a suggestion replaced mid-turn when that turn fails", async () => {
    const { suggest, replace, send, headRev, stored } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await change("6");
    const end = await send();
    const newer = await replace(older, ["lower:1", { x: 5 }]);
    await isReplaced();
    await end({ code: "TURN_CANCELLED", message: "Stopped" });
    await waitFor(() => expect([cards(), lines()]).toEqual([2, []]));
    const own = within(chat().getAllByRole("article")[0] as HTMLElement);
    await waitFor(() => expect(box("Across", own).value).toBe("6"));
    await press("Approve with edits", own);
    await waitFor(() => expect(headRev()).toBe(1));
    expect(await stored(newer)).toBe("rejected");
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

describe("A suggestion that is replaced while you review it", () => {
  const across = () => box("Across").value;
  const isNewer = () => screen.queryByText("This is a newer suggestion.") !== null;
  const saved = async (count: number, { headRev }: { headRev: () => number }) => {
    await waitFor(() => expect(headRev()).toBe(count));
    await waitFor(() => expect(review()).toBeNull());
  };
  const cardNames = () => chat().queryAllByRole("article").length;

  it("slides the outline to the new place when a suggestion is replaced", async () => {
    const { suggest, replace } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    await isAt("4,4");
    document.documentElement.dataset.motion = "full";
    frames = [];
    const waiting = new Map<number, FrameRequestCallback>();
    let rafId = 0;
    let now = performance.now();
    const perfNow = vi.spyOn(performance, "now").mockImplementation(() => now);
    const raf = vi.spyOn(globalThis, "requestAnimationFrame").mockImplementation((cb) => {
      waiting.set(++rafId, cb);
      return rafId;
    });
    const cancel = vi.spyOn(globalThis, "cancelAnimationFrame").mockImplementation((id) => {
      waiting.delete(id);
    });
    const step = () =>
      act(() => {
        const due = [...waiting.values()];
        waiting.clear();
        now += 16;
        for (const run of due) run(now);
      });
    try {
      await replace(older, ["lower:1", { x: 8 }]);
      // Drive 16ms frames deterministically so slow CI hosts cannot skip spring steps.
      for (let i = 0; i < 180 && outlined().join() !== "8,4"; i++) {
        if (waiting.size === 0) await rest(10);
        else step();
      }
    } finally {
      perfNow.mockRestore();
      raf.mockRestore();
      cancel.mockRestore();
    }
    expect(outlined()).toEqual(["8,4"]);
    const reached = [...new Set(frames.flatMap(outlined))].map((at) => Number(at.split(",")[0]));
    // From the one square to the other, and only there while the newer one isn't under review yet.
    expect(reached.filter((x) => x > 4.2 && x < 7.8).length).toBeGreaterThan(2);
    const firstOff = frames.findIndex((frame) => outlined(frame).some((at) => !/^[48],/.test(at)));
    expect(outlined(frames[firstOff]).length).toBe(1);
    await waitFor(() => expect(across()).toBe("8"));
    expect(isNewer()).toBe(true);
    expect(lines()).toEqual(["Replaced by a newer suggestion"]);
    expect(screen.getAllByText("Reviewing on the map")).toHaveLength(1);
    expect(screen.queryByText("The review closed.")).toBeNull();
  });

  it("jumps to the new place with reduced motion, and keeps the focus in the review", async () => {
    const { suggest, replace } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    act(() => button("Approve").focus());
    await replace(older, ["lower:1", { x: 8 }]);
    await isAt("8,4");
    expect(review()?.contains(document.activeElement)).toBe(true);
    await press("Approve");
    await waitFor(() => expect(mark("MOSS WARDEN, 8 across")).toBeTruthy());
  });

  it("waits for you when you adjusted the old one while the agent was working", async () => {
    const { suggest, replace, send } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "5");
    const end = await send();
    await type("Across", "6");
    act(() => button("Approve with edits").focus());
    await replace(older, ["lower:1", { x: 7 }]);
    await end();
    expect(ready()).toBeTruthy();
    expect([across(), isNewer()]).toEqual(["6", false]);
    expect(inReview().queryByRole("button", { name: /^(Approve|Reject)/ })).toBeNull();
    expect(onPage()).toBe(false);
    // Both are on the map, and yours still goes with what you say.
    await isAt("6,4", "7,4");
    await press("Take the newer one");
    await waitFor(() => expect(across()).toBe("7"));
    expect(onPage()).toBe(false);
    expect([isNewer(), ready(), cardNames()]).toEqual([true, null, 0]);
    await press("‹ Close review");
    await waitFor(() => expect(cardNames()).toBe(1));
    expect(lines()).toEqual(["Replaced by a newer suggestion"]);
  });

  it("moves on by itself when you adjusted it before asking", async () => {
    const { suggest, replace, send } = await start();
    let id = await suggest(["lower:1", { x: 4 }]);
    await open();
    // More than one message in a row, each about what is there by then.
    for (const [mine, theirs] of [
      ["5", 6],
      ["7", 8],
    ] as const) {
      await type("Across", mine);
      await waitFor(() =>
        expect(document.querySelector(".crt-chat-picked")?.textContent ?? "").toContain(mine),
      );
      const end = await send();
      id = await replace(id, ["lower:1", { x: theirs }]);
      await end();
      await waitFor(() => expect(across()).toBe(String(theirs)));
      expect([isNewer(), ready()]).toEqual([true, null]);
    }
  });

  it("goes to the last of several replacements, and notices each once", async () => {
    const { suggest, replace, client, headRev, emit } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    // Twice before the app hears of the first.
    const invoke = (name: string, more: Params) =>
      client.invokeCommand(name, {
        ...{ project_id: FAKE_PROJECT_ID, expected_revision: headRev() },
        ...more,
      }) as Promise<{ id: string }>;
    let last = older;
    await act(async () => {
      for (const x of [5, 6]) {
        const edit = { schema_id: "people", entity_id: "lower:1", fields: wire({ x }) };
        const made = await invoke("entity_propose", edit);
        await invoke("changes_reject", { proposal_id: last, reason: `replaced_by:${made.id}` });
        last = made.id;
      }
    });
    await rest();
    await waitFor(() => expect(across()).toBe("6"));
    await type("Across", "9");
    const third = await replace(last, ["lower:1", { x: 7 }]);
    expect(isNewer()).toBe(false);
    await press("Keep this one");
    expect(onPage()).toBe(false);
    act(() => emit("project.updated", {}));
    await rest();
    // Chosen once, until there is another.
    expect([across(), button("Approve with edits").disabled]).toEqual(["9", false]);
    await replace(third, ["lower:1", { x: 8 }]);
    expect(button("Take the newer one")).toBeTruthy();
    await press("Take the newer one");
    await waitFor(() => expect(across()).toBe("8"));
  });

  it("saves what you see when you keep the older one, and settles the newer", async () => {
    const studio = await start();
    const { suggest, replace, sent, stored } = studio;
    const older = await suggest(["lower:1", { x: 4, y: 5 }], ["lower:2", { x: 10 }]);
    await open();
    await type("Across", "6");
    const newer = await replace(older, ["lower:1", { x: 7 }]);
    await press("Keep this one");
    expect(inReview().getByText("Approving this one rejects it.")).toBeTruthy();
    await press("Approve 2 people with edits");
    await saved(1, studio);
    const reason = `The older suggestion was approved with edits instead: ${older}`;
    expect(steps(sent)).toEqual([
      "entity_batch_propose",
      "changes_commit",
      ["changes_reject", newer, reason],
    ]);
    expect((sent[0]?.[1].edits as { fields: unknown }[]).map(({ fields }) => fields)).toEqual([
      wire({ x: 6, y: 5 }),
      wire({ x: 10 }),
    ]);
    expect(await stored(newer)).toBe("rejected");
    await waitFor(() => expect(mark("MOSS WARDEN, 6 across, 5 down")).toBeTruthy());
    expect(outlined()).toEqual([]);
    await waitFor(() =>
      expect(lines()).toEqual([
        "Suggestion for 2 people approved with your edits",
        "Suggestion for People lower:1 not used, as you kept the older one",
      ]),
    );
    expect(screen.queryByText("The review closed.")).toBeNull();
  });

  it("saves the older one also when its last change was undone", async () => {
    const studio = await start();
    const older = await studio.suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    await studio.replace(older, ["lower:1", { x: 7 }]);
    await press("Keep this one");
    await type("Across", "4");
    await press("Approve");
    await saved(1, studio);
    expect(studio.sent.map(([name]) => name)).toContain("entity_propose");
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across")).toBeTruthy());
  });

  it("leaves the newer one waiting when saving the older one fails", async () => {
    let fails = true;
    const studio = await start((name, _params, usual) => {
      if (name === "changes_commit" && fails) throw { code: "IO", message: "The disk is full" };
      return usual();
    });
    const older = await studio.suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    const newer = await studio.replace(older, ["lower:1", { x: 7 }]);
    await press("Keep this one");
    await press("Approve with edits");
    await screen.findByText("The disk is full");
    expect([await studio.stored(newer), studio.headRev(), across()]).toEqual(["pending", 0, "6"]);
    fails = false;
    await press("Approve with edits");
    await saved(1, studio);
    expect(await studio.stored(newer)).toBe("rejected");
  });

  it("keeps both when you close it without choosing, and asks again when you come back", async () => {
    const { suggest, replace } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    await replace(older, ["lower:1", { x: 7 }]);
    await press("‹ Close review");
    await waitFor(() => expect(cardNames()).toBe(2));
    fireEvent.click(chat().getAllByRole("button", { name: "Show on map" })[0] as HTMLElement);
    await waitFor(() => expect(across()).toBe("6"));
    expect(button("Take the newer one")).toBeTruthy();
  });

  it("asks when a drag or half-typed text is under way, and loses neither", async () => {
    const { suggest, replace } = await start();
    const older = await suggest(["lower:1", { x: 4, badge: [3, 4] }]);
    await open();
    await isAt("4,4");
    await type("Badge", "0");
    const newer = await replace(older, ["lower:1", { x: 7 }]);
    expect([ready() !== null, box("Badge").value]).toEqual([true, "0"]);
    await press("Take the newer one");
    await isAt("7,4");
    const at = (x: number) => ({ ...middleOf(x, 4), button: 0, buttons: 1, pointerId: 1 });
    fireEvent.pointerDown(canvas(), at(7));
    for (const x of [8, 9]) fireEvent.pointerMove(canvas(), at(x));
    await rest();
    await replace(newer, ["lower:1", { x: 5 }]);
    expect(ready()).toBeTruthy();
    fireEvent.pointerUp(canvas(), at(9));
    await rest();
    await waitFor(() => expect(across()).toBe("9"));
    await isAt("5,4", "9,4");
  });

  it("saves nothing for a press on one that is replaced before it is sent", async () => {
    let hold: (() => void) | null = null;
    const { suggest, replace, headRev, settle } = await start(async (name, _params, usual) => {
      if (name === "changes_commit")
        await new Promise<void>((go) => {
          hold = go;
        });
      return usual();
    });
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    await press("Approve");
    const newer = await replace(older, ["lower:1", { x: 7 }]);
    // What was pressed stays until it is over.
    expect(across()).toBe("4");
    await act(async () => hold?.());
    await rest();
    await waitFor(() => expect(across()).toBe("7"));
    expect(headRev()).toBe(0);
    // A newer one that is settled or gone too closes it, with what became of that.
    await settle("reject", newer);
    await screen.findByText("The suggestion was rejected.");
  });

  it("saves nothing when it is replaced while a question is open", async () => {
    const { suggest, replace, sent } = await start();
    await suggest(["lower:2", { badge: [3, 4] }]);
    await type("Badge", "0", chat());
    const older = await suggest(["lower:1", { x: 4 }]);
    await waitFor(() =>
      expect(chat().getAllByRole("button", { name: "Show on map" })).toHaveLength(2),
    );
    fireEvent.click(chat().getAllByRole("button", { name: "Show on map" })[1] as HTMLElement);
    await waitFor(() => expect(across()).toBe("4"));
    await type("Across", "6");
    await press("Approve with edits");
    const question = within(await screen.findByRole("dialog"));
    await replace(older, ["lower:1", { x: 7 }]);
    fireEvent.click(question.getByRole("button", { name: "Save anyway" }));
    await rest();
    expect(sent).toEqual([]);
    expect([ready() !== null, across()]).toEqual([true, "6"]);
  });

  it("rejects the newer one too when the older is replaced while its edits are saved", async () => {
    let hold: (() => void) | null = null;
    const studio = await start(async (name, _params, usual) => {
      if (name === "changes_commit")
        await new Promise<void>((go) => {
          hold = go;
        });
      return usual();
    });
    const older = await studio.suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    await press("Approve with edits");
    const newer = await studio.replace(older, ["lower:1", { x: 7 }]);
    await act(async () => hold?.());
    await saved(1, studio);
    expect(await studio.stored(newer)).toBe("rejected");
  });

  it("goes on with the older one when the newer is settled before you choose", async () => {
    const studio = await start();
    const older = await studio.suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    const newer = await studio.replace(older, ["lower:1", { x: 7 }]);
    await studio.settle("reject", newer);
    expect([ready(), across()]).toEqual([null, "6"]);
    await press("Approve with edits");
    await saved(1, studio);
    await waitFor(() =>
      expect(lines()).toEqual([
        "Suggestion for People lower:1 approved with your edits",
        "Suggestion for People lower:1 rejected",
      ]),
    );
  });

  it("still marks the older one approved when rejecting the newer fails concurrently", async () => {
    const studio = await start((name, _params, usual) => {
      if (name === "changes_reject")
        throw { code: "PROPOSAL_CONSUMED", message: "Already settled" };
      return usual();
    });
    const older = await studio.suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    await studio.replace(older, ["lower:1", { x: 7 }]);
    await press("Keep this one");
    await press("Approve with edits");
    await saved(1, studio);
    await waitFor(() =>
      expect(lines()).toEqual(["Suggestion for People lower:1 approved with your edits"]),
    );
  });

  it("saves nothing when a chat card is replaced while a confirmation dialog is open", async () => {
    const studio = await start();
    await studio.suggest(["lower:2", { badge: [3, 4] }]);
    await type("Badge", "0", chat());
    const older = await studio.suggest(["lower:1", { x: 4 }]);
    await waitFor(() => expect(chat().getAllByRole("article")).toHaveLength(2));
    const own = () => within(chat().getAllByRole("article")[1] as HTMLElement);
    await type("Across", "6", own());
    await press("Approve with edits", own());
    const dialog = within(await screen.findByRole("dialog"));
    const newer = await studio.replace(older, ["lower:1", { x: 7 }]);
    fireEvent.click(dialog.getByRole("button", { name: "Save anyway" }));
    await rest();
    expect(studio.sent).toEqual([]);
    expect(studio.headRev()).toBe(0);
    expect(await studio.stored(newer)).toBe("pending");
    expect(own().getByText(/Nothing was saved, because a newer suggestion arrived/)).toBeTruthy();
    // Pressing Approve again after seeing the newer suggestion now proceeds.
    await press("Approve with edits", own());
    fireEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", { name: "Save anyway" }),
    );
    await waitFor(() => expect(studio.headRev()).toBe(1));
    expect(await studio.stored(newer)).toBe("rejected");
  });

  it("closes when the game moves on, as neither can be approved then", async () => {
    const { suggest, replace, settle } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    await settle("commit", await replace(older, ["lower:1", { x: 7 }]));
    await waitFor(() => expect(review()).toBeNull());
    expect(screen.getByText("The review closed.").parentElement?.textContent).toMatch(
      /It was made for the original game, but the game is now v1/,
    );
  });

  it("lets you reject the older one that you kept, and the newer still waits", async () => {
    const { suggest, replace, stored, sent } = await start();
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    await type("Across", "6");
    const newer = await replace(older, ["lower:1", { x: 7 }]);
    await press("Keep this one");
    await press("Reject");
    await waitFor(() => expect(review()).toBeNull());
    expect([await stored(newer), sent, lines()]).toEqual([
      "pending",
      [],
      ["Replaced by a newer suggestion"],
    ]);
    expect(screen.queryByText("The review closed.")).toBeNull();
  });

  it("goes to someone else when the newer one leaves out whom you looked at", async () => {
    const { suggest, replace } = await start();
    const older = await suggest(["lower:1", { x: 4 }], ["lower:2", { x: 10 }]);
    await open();
    const newer = await replace(older, ["lower:2", { x: 9 }]);
    await waitFor(() => expect(across()).toBe("9"));
    await isAt("9,3");
    // On another map it waits there, as only you change the map.
    await replace(newer, ["hold:1", { x: 4 }]);
    await waitFor(() => expect(across()).toBe("4"));
    expect(canvas().getAttribute("aria-label")).toContain("Map of Lower Stair,");
    await press("Show on map");
    await waitFor(() => expect(canvas().getAttribute("aria-label")).toContain("Map of Hold,"));
    expect(review()?.contains(document.activeElement)).toBe(true);
    await isAt("4,1");
  });
});

describe("Your own changes behind a suggestion", () => {
  const editor = () => within(document.querySelector(".crt-map-viewer") as HTMLElement);
  const own = (name: string) => box(name, editor()).value;
  const pick = async () => {
    fireEvent.click(mark("MOSS WARDEN"));
    await waitFor(() => box("Across", editor()));
  };
  const setAside = () => review() && inReview().queryByText(/^Your changes are set aside\./);
  const question = () => screen.queryByRole("dialog", { name: /\?$/ });
  /** Badge and Sight belong to a member of a group, whom a change to Across removes. */
  const members: Answer = async (name, params, usual) => {
    const reply = structuredClone(await usual()) as never;
    if (name === "entity_schemas") {
      const { schemas, ...rest } = reply as { schemas: { fields: { name: string }[] }[] };
      const display = { group: "Helper", member: 1, short_label: null, names: null };
      const isTheirs = (field: string) => ["badge", "sight"].includes(field);
      return {
        ...rest,
        schemas: schemas.map((schema) => ({
          ...schema,
          fields: schema.fields.map((field) =>
            isTheirs(field.name)
              ? { ...field, display: { ...display, picture: null, technical: false } }
              : field,
          ),
        })),
      };
    }
    if (name !== "change_preview") return reply;
    const { records, ...rest } = reply as {
      records: { after: { record: { fields: Record<string, unknown> } } | null }[];
    };
    const moves = (at: number) => "x" in (params.edits as { fields: object }[])[at]!.fields;
    records.forEach(({ after }, at) => {
      if (!after || !moves(at)) return;
      const { badge: _, sight: __, ...left } = after.record.fields;
      after.record.fields = left;
    });
    return { ...rest, records };
  };

  it("sets your changes aside while a suggestion for the same person is open, and brings them back", async () => {
    const { suggest, headRev, sent } = await start();
    await suggest(["lower:1", { x: 4 }]);
    await open();
    expect(setAside()).toBeNull();
    await press("‹ Close review");
    await pick();
    await type("Across", "7", editor());
    await type("Badge", "0", editor());
    await open();
    expect(setAside()).toBeTruthy();
    expect(box("Across").value).toBe("4");
    await press("‹ Close review");
    expect([own("Across"), own("Badge")]).toEqual(["7", "0"]);
    await open();
    await press("Reject");
    await waitFor(() => expect(review()).toBeNull());
    expect([own("Across"), own("Badge"), headRev()]).toEqual(["7", "0", 0]);
    expect(sent.map(([name]) => name)).toEqual(["changes_reject"]);
  });

  it("asks before approving only when a change of yours would be lost, and names it", async () => {
    const { suggest, headRev, sent } = await start(members);
    await pick();
    await type("Sight", "6", editor());
    await suggest(["lower:1", { x: 4 }], ["lower:2", { x: 10 }]);
    await open();
    await press("Approve 2 people");
    const asks = within(await screen.findByRole("dialog", { name: "Discard unsaved edits?" }));
    expect(
      asks.getByText(
        "This removes Helper 2 Sight, so your unsaved change to it on the map will be lost.",
      ),
    ).toBeTruthy();
    fireEvent.click(asks.getByRole("button", { name: "Keep editing" }));
    await rest();
    expect([sent, headRev(), button("Approve 2 people").disabled]).toEqual([[], 0, false]);
    // The chat asks the same, and only once.
    await press("‹ Close review");
    await press("Approve 2 people", chat());
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(headRev()).toBe(1));
    expect(question()).toBeNull();
  });

  it("asks one question when a half-typed value would go too", async () => {
    const { suggest, headRev } = await start(members);
    await suggest(["lower:2", { badge: [3, 4] }]);
    await type("Badge", "0", chat());
    await pick();
    await type("Sight", "6", editor());
    await suggest(["lower:1", { x: 4 }]);
    const cards = chat().getAllByRole("article");
    await press("Show on map", within(cards[1] as HTMLElement));
    await waitFor(() => expect(box("Across").value).toBe("4"));
    await press("Approve");
    const asks = await screen.findAllByRole("dialog", { name: /\?$/ });
    expect(asks).toHaveLength(1);
    expect(asks[0]?.textContent).toMatch(
      /This removes Helper 2 Sight, .* It also makes your edits on the suggestion for .* out of date\./,
    );
    fireEvent.click(screen.getByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(headRev()).toBe(1));
    expect(question()).toBeNull();
  });

  it("does not ask when the suggestion already has the same values", async () => {
    const { suggest, headRev } = await start();
    await pick();
    await type("Across", "4", editor());
    await suggest(["lower:1", { x: 4 }]);
    await open();
    await press("Approve");
    expect(question()).toBeNull();
    await waitFor(() => expect(headRev()).toBe(1));
    await waitFor(() => expect(mark("MOSS WARDEN, 4 across")).toBeTruthy());
    expect(screen.queryByText(/changes?, not saved/)).toBeNull();
  });

  it("does not ask about a different value either, as it is still yours after", async () => {
    const { suggest, headRev } = await start();
    await pick();
    await type("Across", "7", editor());
    await type("Sight", "6", editor());
    await suggest(["lower:1", { x: 4 }]);
    await open();
    await press("Approve");
    expect(question()).toBeNull();
    await waitFor(() => expect(headRev()).toBe(1));
    await waitFor(() => expect([own("Across"), own("Sight")]).toEqual(["7", "6"]));
    expect(await screen.findByText("2 changes, not saved", { selector: "output" })).toBeTruthy();
  });

  it("keeps set-aside changes when a newer version arrives", async () => {
    const { suggest, replace, settle } = await start();
    await pick();
    await type("Sight", "6", editor());
    const older = await suggest(["lower:1", { x: 4 }]);
    await open();
    const newer = await replace(older, ["lower:1", { x: 5 }]);
    await waitFor(() => expect(box("Across").value).toBe("5"));
    expect(setAside()).toBeTruthy();
    // Saved from somewhere else.
    await settle("commit", newer);
    await waitFor(() => expect(review()).toBeNull());
    await waitFor(() => expect([own("Across"), own("Sight")]).toEqual(["5", "6"]));
    expect(await screen.findByText("1 change, not saved", { selector: "output" })).toBeTruthy();
  });

  it("rechecks lost map edits against the resolved preview when Approve is pressed while updating", async () => {
    let release = () => {};
    const slowRemoval: Answer = async (name, params, usual) => {
      if (name === "entity_schemas") return members(name, params, usual);
      if (name !== "change_preview") return usual();
      const edits = params.edits as { fields: { x?: { value: number } } }[];
      if (edits.some((edit) => edit.fields.x?.value === 6)) {
        await new Promise<void>((done) => {
          release = done;
        });
        return members(name, params, usual);
      }
      return usual();
    };
    const { suggest, headRev, sent } = await start(slowRemoval);
    await pick();
    await type("Sight", "6", editor());
    await suggest(["lower:1", { x: 4 }]);
    await open();
    fireEvent.change(box("Across"), { target: { value: "6" } });
    fireEvent.click(button("Approve with edits"));
    await rest();
    expect([sent, headRev(), question()]).toEqual([[], 0, null]);

    await act(async () => release());
    const asks = within(await screen.findByRole("dialog", { name: "Discard unsaved edits?" }));
    expect(
      asks.getByText(
        "This removes Helper 2 Sight, so your unsaved change to it on the map will be lost.",
      ),
    ).toBeTruthy();
    expect([sent, headRev()]).toEqual([[], 0]);
    fireEvent.click(asks.getByRole("button", { name: "Keep editing" }));
    await rest();
    expect([sent, headRev(), button("Approve with edits").disabled]).toEqual([[], 0, false]);

    await press("Approve with edits");
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(headRev()).toBe(1));
    expect(question()).toBeNull();
  });
});
