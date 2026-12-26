// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { createMapStore } from "../map/mapStore";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { useMapPick } from "./MapChip";

const drawn = vi.hoisted(() => vi.fn());
vi.mock("../map/MapViewer", async (load) => {
  const real = await load<typeof import("../map/MapViewer")>();
  const MapViewer = (props: Parameters<typeof real.MapViewer>[0]) => {
    drawn();
    return real.MapViewer(props);
  };
  return { ...real, MapViewer };
});

beforeEach(() => {
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  localStorage.setItem("cartridge.ui.motion", "reduced");
  stubStageSize(400, 300);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

type Params = Record<string, unknown>;
type Answer = (name: string, params: Params, usual: () => Promise<unknown>) => unknown;
interface Options {
  readonly answer?: Answer;
  readonly maps?: boolean;
  readonly configured?: boolean;
  readonly mode?: "tauri";
}

async function start({ answer, maps = true, configured = true, mode }: Options = {}) {
  const kinds = [...(maps ? ["map_view"] : []), "entity_read", "entity_edit", "byte_diff"];
  const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
  const studio = createFakeStudio({ capabilities: capabilities as never, configured, mode });
  const usual = studio.client.invokeCommand;
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) =>
      answer ? answer(name, params, () => usual(name, params)) : usual(name, params),
  };
  const { rerender } = render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  /** Opens the same project again from nothing, which closes the chat for a moment. */
  const connectAgain = () =>
    rerender(<App client={{ ...client }} initialProjectId={FAKE_PROJECT_ID} />);
  return { ...studio, connectAgain };
}
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
async function startOnMap(options?: Options) {
  const studio = await start(options);
  fireEvent.click(rail("Map"));
  await waitFor(() => expect(listed("MOSS WARDEN")).toBeTruthy());
  return studio;
}
const rest = () => act(() => new Promise((done) => setTimeout(done, 40)));

const row = () => document.querySelector<HTMLElement>(".crt-chat-picked");
const chip = () => row()?.querySelector(".crt-chat-picked-words")?.textContent ?? null;
const shows = (text: string | null) => waitFor(() => expect(chip()).toBe(text));
const listed = (name: string) =>
  [...document.querySelectorAll<HTMLElement>(".crt-map-event-item")].find((each) =>
    each.textContent?.startsWith(name),
  ) as HTMLElement;
const backToList = () => fireEvent.click(screen.getByRole("button", { name: "‹ On this map" }));
const leaveOut = () => within(row() as HTMLElement).getByRole("button", { name: /^Leave out/ });
const box = () => screen.getByLabelText<HTMLTextAreaElement>("Message");
const type = (value: string) => fireEvent.change(box(), { target: { value } });
const press = () => fireEvent.keyDown(box(), { key: "Enter" });
const send = (text: string) => {
  type(text);
  press();
};
const refused = () => screen.findByRole("alert");
const sentWith = () =>
  [...document.querySelectorAll(".crt-chat-prompt .crt-attachment")].map((li) => li.textContent);

const WARDEN = "MOSS WARDEN · Lower Stair";
const WARDEN_LINE =
  "- People: MOSS WARDEN, 2 across, 4 down on Lower Stair [schema_id=people entity_id=lower:1]";
const HEADER = "\n\nAttached records and bytes:\n";

/** Changes who is on a map, for reads of any version or only for the check before sending. */
const change =
  (marks: (marks: Params[]) => Params[], { onlyCheck = true } = {}): Answer =>
  async (name, params, usual) => {
    const reply = (await usual()) as { look: { marks: Params[] } };
    if (name !== "map_look" || (onlyCheck && params.rev !== undefined)) return reply;
    return { ...reply, look: { ...reply.look, marks: marks(reply.look.marks) } };
  };
const withoutWarden = (marks: Params[]) => marks.filter(({ name }) => name !== "MOSS WARDEN");
const isCheck = (name: string, params: Params) => name === "map_look" && params.rev === undefined;

it("shows who is picked, and sends their exact id", async () => {
  const { prompts } = await startOnMap();
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  send("Make him tougher");
  await waitFor(() => expect(prompts).toEqual([`Make him tougher${HEADER}${WARDEN_LINE}`]));
  expect(chip()).toBe(WARDEN);
});

it("shows the map when nobody is picked, and a door as its square", async () => {
  const { prompts } = await startOnMap();
  await shows("Lower Stair");
  send("What is here?");
  await waitFor(() =>
    expect(prompts).toEqual([`What is here?${HEADER}- Lower Stair [map_id=lower]`]),
  );
  await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeTruthy());
  fireEvent.click(listed("Door"));
  await shows("5 across, 7 down · Lower Stair");
  send("Where does it go?");
  const line = "- 5 across, 7 down on Lower Stair [map_id=lower x=5 y=7]";
  await waitFor(() => expect(prompts[1]).toBe(`Where does it go?${HEADER}${line}`));
});

it("shows and sends a name with nothing to see as no name", async () => {
  const blank = (marks: Params[]) =>
    marks.map((mark) => (mark.name === "Person 3" ? { ...mark, name: "\u200b" } : mark));
  const { prompts } = await startOnMap({ answer: change(blank, { onlyCheck: false }) });
  fireEvent.click(listed("\u200b"));
  await shows("No name · Lower Stair");
  expect(leaveOut().getAttribute("aria-label")).toBe("Leave out No name");
  send("Who is this?");
  await waitFor(() => expect(prompts[0]).toContain("- People: No name, "));
});

it("follows a pick made by keyboard, another map and a closed panel", async () => {
  await startOnMap();
  await shows("Lower Stair");
  const mark = document.querySelector<HTMLElement>('.crt-map-mark[aria-label^="MOSS WARDEN"]');
  act(() => mark?.focus());
  // A key that presses a button reaches it as a click without a pointer.
  fireEvent.click(mark as HTMLElement, { detail: 0 });
  await shows(WARDEN);
  backToList();
  await shows("Lower Stair");
  fireEvent.click(listed("Door"));
  fireEvent.click(await screen.findByRole("button", { name: "Go to Hold" }));
  await shows("Hold");
  fireEvent.click(rail("Records"));
  expect(row()).toBeNull();
  fireEvent.click(rail("Map"));
  await shows("Hold");
  fireEvent.click(rail("Map"));
  expect(row()).toBeNull();
});

it("shows nobody while another map is still read", async () => {
  let release = () => {};
  const held = new Promise<void>((done) => {
    release = done;
  });
  await startOnMap({
    answer: async (name, params, usual) => {
      if (name === "map_look" && params.map_id === "hold") await held;
      return usual();
    },
  });
  fireEvent.click(listed("Door"));
  await shows("5 across, 7 down · Lower Stair");
  fireEvent.click(await screen.findByRole("button", { name: "Go to Hold" }));
  // The place for it stays, so the box doesn't jump.
  expect(row()).not.toBeNull();
  expect(chip()).toBeNull();
  await act(async () => release());
  await shows("Hold");
});

it("keeps the chip in a narrow window, where the map has to close to reach the chat", async () => {
  window.innerWidth = 900;
  await startOnMap();
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  fireEvent.click(rail("Map"));
  await shows(WARDEN);
});

it("leaves the chip out after ×, until someone else is picked", async () => {
  const { prompts } = await startOnMap();
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  expect(leaveOut().getAttribute("aria-label")).toBe("Leave out MOSS WARDEN");
  fireEvent.click(leaveOut());
  expect(chip()).toBeNull();
  expect(row()).not.toBeNull();
  expect(document.activeElement).toBe(box());
  // Closing the map picks nobody else.
  fireEvent.click(rail("Map"));
  fireEvent.click(rail("Map"));
  await rest();
  expect(chip()).toBeNull();
  send("Hello");
  await waitFor(() => expect(prompts).toEqual(["Hello"]));
  await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeTruthy());

  fireEvent.click(await screen.findByRole("button", { name: "‹ On this map" }));
  await shows("Lower Stair");
  fireEvent.click(listed("Person 3"));
  await shows("Person 3 · Lower Stair");
  backToList();
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
});

it("leaves out the map after × as well, until someone is picked", async () => {
  const { prompts } = await startOnMap();
  await shows("Lower Stair");
  fireEvent.click(leaveOut());
  expect(chip()).toBeNull();
  send("Hello");
  await waitFor(() => expect(prompts).toEqual(["Hello"]));
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
});

it("leaves out every map after ×, also one the agent opens, until someone is picked", async () => {
  const { client } = createFakeStudio();
  const store = createMapStore();
  store.dispatch({ type: "openMap", mapId: "lower" });
  const { result } = renderHook(() =>
    useMapPick({ client, projectId: FAKE_PROJECT_ID, headRev: 0, schemas: [] }, store),
  );
  await waitFor(() => expect(result.current?.attachment).toMatchObject({ mapId: "lower" }));
  act(() => result.current?.leaveOut());
  const look = { mapId: "hold", key: null, square: null, seq: 1 };
  act(() => store.dispatch({ type: "agentLook", look }));
  act(() => store.dispatch({ type: "goToAgent" }));
  expect(store.getSnapshot().mapId).toBe("hold");
  await rest();
  expect(result.current?.attachment).toBeNull();
  act(() => store.dispatch({ type: "openMap", mapId: "lower" }));
  await rest();
  expect(result.current?.attachment).toBeNull();
  act(() => store.dispatch({ type: "pick", pick: { mapId: "lower", key: "people#lower:1" } }));
  await waitFor(() => expect(result.current?.attachment).toMatchObject({ entityId: "lower:1" }));
  act(() => store.dispatch({ type: "clearPick" }));
  expect(result.current?.attachment).toMatchObject({ mapId: "lower" });
});

it("shows everything it sent on the sent message", async () => {
  await startOnMap();
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  fireEvent.change(box(), { target: { value: "Look @0x10", selectionStart: 10 } });
  await screen.findByRole("option");
  press();
  press();
  await waitFor(() =>
    expect(sentWith()).toEqual([
      "People: MOSS WARDEN, 2 across, 4 down on Lower Stair",
      "Bytes 0x00000010",
    ]),
  );
});

it("sends someone who is also attached once", async () => {
  const { prompts } = await startOnMap();
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  fireEvent.change(box(), { target: { value: "Compare @lower:1", selectionStart: 16 } });
  await waitFor(() => expect(screen.getByRole("option").textContent).toContain("People"));
  press();
  press();
  await waitFor(() => expect(prompts[0]?.match(/entity_id=lower:1\]/g)).toHaveLength(1));
});

it("does not send a chip whose person is gone, and says so", async () => {
  const { prompts } = await startOnMap({ answer: change(withoutWarden) });
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  send("Make him tougher");
  expect((await refused()).textContent).toContain("MOSS WARDEN isn't on the map any more");
  expect(prompts).toEqual([]);
  expect(box().value).toBe("Make him tougher");
  expect(chip()).toBe("Your pick is gone, so it isn't sent");
  press();
  await waitFor(() => expect(prompts).toEqual(["Make him tougher"]));
});

it("says at once that a new version no longer has them", async () => {
  let isGone = false;
  const gone = change(withoutWarden, { onlyCheck: false });
  const { client } = await startOnMap({
    answer: (name, params, usual) => (isGone ? gone(name, params, usual) : usual()),
  });
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  isGone = true;
  const target = { project_id: FAKE_PROJECT_ID, schema_id: "rooms", entity_id: "0" };
  const edit = { expected_revision: 0, fields: { light: { kind: "u8", value: 9 } } };
  await act(async () => {
    const made = await client.invokeCommand("entity_propose", { ...target, ...edit });
    const { id: proposal_id } = made as { id: string };
    await client.invokeCommand("changes_commit", { project_id: FAKE_PROJECT_ID, proposal_id });
  });
  await shows("Your pick is gone, so it isn't sent");
  expect(within(row() as HTMLElement).getByRole("status").textContent).toBe(chip());
  fireEvent.click(leaveOut());
  expect(chip()).toBeNull();
});

it("does not call someone gone before the newest version is read", async () => {
  let release = () => {};
  const held = new Promise<void>((done) => {
    release = done;
  });
  const { client } = createFakeStudio();
  const answer = change((marks) => withoutWarden(marks), { onlyCheck: false });
  const reading: StudioClient = {
    ...client,
    invokeCommand: async (name, params) => {
      const usual = () => client.invokeCommand(name, params);
      if (params.rev === 0) return answer(name, params, usual);
      await held;
      return usual();
    },
  };
  const store = createMapStore();
  store.dispatch({ type: "openMap", mapId: "lower" });
  const { result, rerender } = renderHook(
    ({ headRev }) =>
      useMapPick({ client: reading, projectId: FAKE_PROJECT_ID, headRev, schemas: [] }, store),
    { initialProps: { headRev: 0 } },
  );
  await waitFor(() => expect(result.current?.attachment?.kind).toBe("map"));
  rerender({ headRev: 1 });
  act(() => store.dispatch({ type: "pick", pick: { mapId: "lower", key: "people#lower:1" } }));
  expect(result.current).toMatchObject({ attachment: null, problem: null });
  await act(async () => release());
  await waitFor(() => expect(result.current?.attachment).toMatchObject({ entityId: "lower:1" }));
});

it("sends where they stand now, but not someone else with their id", async () => {
  let now: Params = { x: 3 };
  const { prompts } = await startOnMap({
    answer: change((marks) =>
      marks.map((mark) => (mark.name === "MOSS WARDEN" ? { ...mark, ...now } : mark)),
    ),
  });
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  send("One");
  await waitFor(() => expect(prompts[0]).toContain("MOSS WARDEN, 3 across, 4 down"));
  await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeTruthy());
  now = { name: "REED CANTOR" };
  send("Two");
  expect((await refused()).textContent).toContain("MOSS WARDEN has changed");
  expect(prompts).toHaveLength(1);
  expect(box().value).toBe("Two");
  // What it said was about that pick.
  backToList();
  await shows("Lower Stair");
  expect(screen.queryByRole("alert")).toBeNull();
});

it.each([
  ["fails", () => Promise.reject({ code: "INTERNAL", message: "disk is busy" }), "disk is busy"],
  ["can't be read", () => Promise.resolve({ look: null }), "couldn't be read"],
])("keeps the message when the check %s", async (_how, reply, reason) => {
  const { prompts } = await startOnMap({
    answer: (name, params, usual) => (isCheck(name, params) ? reply() : usual()),
  });
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  send("Make him tougher");
  expect((await refused()).textContent).toContain(reason);
  expect(box().value).toBe("Make him tougher");
  expect(chip()).toBe(WARDEN);
  expect(prompts).toEqual([]);
  fireEvent.click(leaveOut());
  expect(screen.queryByRole("alert")).toBeNull();
  press();
  await waitFor(() => expect(prompts).toEqual(["Make him tougher"]));
});

it.each([
  ["a map", null, "Lower Stair couldn't", /Leave out Lower Stair/],
  ["a door", "Door", "What's at 5 across, 7 down couldn't", /Leave out 5 across, 7 down/],
  ["a person", "MOSS WARDEN", "MOSS WARDEN couldn't", /Leave out MOSS WARDEN/],
])("says in plain words that %s couldn't be checked", async (_what, name, start, label) => {
  const busy = () => Promise.reject({ code: "INTERNAL", message: "The disk is busy." });
  await startOnMap({ answer: (n, params, usual) => (isCheck(n, params) ? busy() : usual()) });
  if (name) fireEvent.click(listed(name));
  await waitFor(() => expect(leaveOut().getAttribute("aria-label")).toMatch(label));
  send("Hello");
  expect((await refused()).textContent).toContain(
    `${start} be checked: The disk is busy. Your message wasn't sent. Send it again, or press × to leave this out.`,
  );
});

it.each([
  ["a door", "Door", "What's at 5 across, 7 down"],
  ["a person", "MOSS WARDEN", "MOSS WARDEN"],
])("says in plain words that %s is gone", async (_what, name, start) => {
  await startOnMap({ answer: change(() => []) });
  fireEvent.click(listed(name));
  await waitFor(() => expect(chip()).toContain(" · Lower Stair"));
  send("Hello");
  expect((await refused()).textContent).toContain(
    `${start} isn't on the map any more. Your message wasn't sent. Send it again to go without your pick.`,
  );
});

it("keeps what else went wrong when someone else is picked", async () => {
  let isBusy = false;
  const busy = () => Promise.reject({ code: "INTERNAL", message: "disk is busy" });
  const { client } = await startOnMap({
    answer: (name, params, usual) => (isBusy && isCheck(name, params) ? busy() : usual()),
  });
  send("Hello");
  await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeTruthy());
  isBusy = true;
  send("Again");
  expect((await refused()).textContent).toContain("disk is busy");
  const agent = client.agent as NonNullable<StudioClient["agent"]>;
  vi.spyOn(agent, "newChat").mockRejectedValueOnce({ code: "INTERNAL", message: "no new chat" });
  fireEvent.click(screen.getByRole("button", { name: "New chat" }));
  await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("no new chat"));
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  expect(screen.getByRole("alert").textContent).toContain("no new chat");
});

it("doesn't go back to an older version that answers late", async () => {
  let release = () => {};
  const held = new Promise<void>((done) => {
    release = done;
  });
  const { client } = createFakeStudio();
  const reading: StudioClient = {
    ...client,
    invokeCommand: async (name, params) => {
      const usual = () => client.invokeCommand(name, params);
      if (params.rev !== 0) return usual();
      await held;
      return change(withoutWarden, { onlyCheck: false })(name, params, usual);
    },
  };
  const store = createMapStore();
  store.dispatch({ type: "pick", pick: { mapId: "lower", key: "people#lower:1" } });
  const { result, rerender } = renderHook(
    ({ headRev }) =>
      useMapPick({ client: reading, projectId: FAKE_PROJECT_ID, headRev, schemas: [] }, store),
    { initialProps: { headRev: 0 } },
  );
  rerender({ headRev: 1 });
  await waitFor(() => expect(result.current?.attachment).toMatchObject({ entityId: "lower:1" }));
  await act(async () => release());
  await rest();
  expect(result.current?.attachment).toMatchObject({ entityId: "lower:1" });
});

it("refuses a check that answers about another map with the same name", async () => {
  const { prompts } = await startOnMap({
    answer: async (name, params, usual) => {
      const reply = (await usual()) as { look: { map: Params } };
      if (!isCheck(name, params)) return reply;
      return { ...reply, look: { ...reply.look, map: { ...reply.look.map, id: "other" } } };
    },
  });
  await shows("Lower Stair");
  send("Hello");
  expect((await refused()).textContent).toContain("The answer was for a different map");
  expect(prompts).toEqual([]);
});

/** A chat whose check waits until it is let go. */
async function startSlow(answer: Answer = (_n, _p, usual) => usual()) {
  let release = () => {};
  const held = new Promise<void>((done) => {
    release = done;
  });
  const studio = await startOnMap({
    answer: async (name, params, usual) => {
      if (isCheck(name, params)) await held;
      return answer(name, params, usual);
    },
  });
  fireEvent.click(listed("MOSS WARDEN"));
  await shows(WARDEN);
  const checks = () => studio.calls.filter(([name, params]) => isCheck(name, params)).length;
  return { ...studio, checks, release: () => act(async () => release()) };
}

it("sends once, with who was shown when Send was pressed", async () => {
  const { prompts, checks, release } = await startSlow();
  send("Make him tougher");
  send("Again");
  backToList();
  fireEvent.click(listed("Person 3"));
  await shows("Person 3 · Lower Stair");
  expect(prompts).toEqual([]);
  await release();
  await waitFor(() => expect(prompts).toEqual([`Make him tougher${HEADER}${WARDEN_LINE}`]));
  await rest();
  expect(prompts).toHaveLength(1);
  expect(checks()).toBe(1);
  expect(box().value).toBe("Again");
});

it("says why a slow check failed, also when someone else was picked meanwhile", async () => {
  const { prompts, release } = await startSlow(change(withoutWarden));
  send("Make him tougher");
  backToList();
  fireEvent.click(listed("Person 3"));
  await shows("Person 3 · Lower Stair");
  await release();
  expect((await refused()).textContent).toContain("MOSS WARDEN isn't on the map any more");
  expect(box().value).toBe("Make him tougher");
  expect(prompts).toEqual([]);
  // Whoever is picked now is still there.
  expect(chip()).toBe("Person 3 · Lower Stair");
});

it("gives the message back when Stop is pressed during the check, with what was typed since", async () => {
  const { client, prompts, release } = await startSlow();
  const cancel = vi.spyOn(client.agent as NonNullable<StudioClient["agent"]>, "cancelTurn");
  send("Make him tougher");
  type("And faster");
  fireEvent.click(screen.getByRole("button", { name: "Stop (Esc)" }));
  await waitFor(() => expect(box().value).toBe("Make him tougher\nAnd faster"));
  expect(screen.queryByRole("alert")).toBeNull();
  await release();
  await rest();
  expect(prompts).toEqual([]);
  expect(cancel).not.toHaveBeenCalled();
});

it("gives up on a check that takes too long, and says so like any other", async () => {
  const { prompts, release } = await startSlow();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    send("Make him tougher");
    await act(() => vi.advanceTimersByTimeAsync(9_900));
    expect(screen.queryByRole("alert")).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(200));
  } finally {
    vi.useRealTimers();
  }
  expect((await refused()).textContent).toContain(
    "MOSS WARDEN couldn't be checked: it took too long. Your message wasn't sent.",
  );
  expect(box().value).toBe("Make him tougher");
  await release();
  await rest();
  expect(prompts).toEqual([]);
});

it.each([
  ["the message box", box],
  ["the map", () => document.querySelector<HTMLElement>(".crt-map-mark") as HTMLElement],
  ["nothing", () => document.body],
])("stops the check on Escape before anything on the map, with focus on %s", async (_on, at) => {
  const { prompts, release } = await startSlow();
  send("Make him tougher");
  fireEvent.keyDown(at(), { key: "Escape" });
  await waitFor(() => expect(box().value).toBe("Make him tougher"));
  expect(chip()).toBe(WARDEN);
  await release();
  await rest();
  expect(prompts).toEqual([]);
  // The next one is for the map again.
  fireEvent.keyDown(document.body, { key: "Escape" });
  await shows("Lower Stair");
});

it("closes an open list on Escape before it stops the check", async () => {
  const { prompts, release } = await startSlow();
  send("Make him tougher");
  fireEvent.change(box(), { target: { value: "And @0x10", selectionStart: 9 } });
  await screen.findByRole("option");
  fireEvent.keyDown(box(), { key: "Escape" });
  expect(screen.queryByRole("option")).toBeNull();
  await release();
  await waitFor(() => expect(prompts).toHaveLength(1));
});

it("does not send once the project is closed during the check", async () => {
  const { prompts, release } = await startSlow();
  send("Make him tougher");
  cleanup();
  await release();
  await rest();
  expect(prompts).toEqual([]);
});

it("is hidden when the built-in agent isn't set up, or the game has no maps", async () => {
  await startOnMap({ configured: false });
  await rest();
  expect(row()).toBeNull();
  cleanup();
  const { prompts } = await start({ maps: false });
  fireEvent.click(rail("Map"));
  await rest();
  expect(row()).toBeNull();
  send("Hello");
  await waitFor(() => expect(prompts).toEqual(["Hello"]));
});

it("keeps the message while the library is open", async () => {
  await startOnMap({ mode: "tauri" });
  fireEvent.change(box(), { target: { value: "Half a thought @0x10", selectionStart: 20 } });
  await screen.findByRole("option");
  press();
  const library = () => fireEvent.click(screen.getByRole("button", { name: /library/i }));
  library();
  await waitFor(() => expect(screen.queryByRole("main", { name: "Agent chat" })).toBeNull());
  library();
  await screen.findByRole("main", { name: "Agent chat" });
  expect(box().value).toBe("Half a thought ");
  expect(screen.getByRole("list", { name: "Attached" }).textContent).toContain("0x00000010");
});

/** Sends one message, and writes another that has something attached before it fails. */
async function failLate(record: (studio: Awaited<ReturnType<typeof start>>) => void) {
  const studio = await start();
  const agent = studio.client.agent as NonNullable<StudioClient["agent"]>;
  let fail = () => {};
  vi.spyOn(agent, "sendMessage").mockReturnValue(
    new Promise((_, reject) => {
      fail = () => reject({ code: "NOT_CONFIGURED", message: "no key" });
    }),
  );
  send("First");
  await waitFor(() => expect(agent.sendMessage).toHaveBeenCalled());
  fireEvent.change(box(), { target: { value: "Second @0x10", selectionStart: 12 } });
  await screen.findByRole("option");
  press();
  record(studio);
  await act(async () => fail());
  expect((await refused()).textContent).toContain("no key");
  expect(screen.getByRole("list", { name: "Attached" }).textContent).toContain("0x00000010");
}

it("gives back a message refused before it was recorded, with all that was written since", async () => {
  await failLate(() => {});
  expect(box().value).toBe("First\nSecond ");
});

it("doesn't write a recorded message again, also when a long turn pushed it out", async () => {
  await failLate(({ emit }) => {
    act(() => emit("agent.prompt", { turn_id: "t", text: "First" }));
    act(() => {
      for (let i = 0; i < 600; i += 1) emit("agent.tool_call", { turn_id: "t", call_id: `${i}` });
    });
    expect(screen.queryByText("First")).toBeNull();
  });
  expect(box().value).toBe("Second ");
});

it("draws nothing outside the chat while you type", async () => {
  await startOnMap();
  await shows("Lower Stair");
  await rest();
  drawn.mockClear();
  type("M");
  type("Ma");
  await rest();
  expect(box().value).toBe("Ma");
  expect(drawn).not.toHaveBeenCalled();
});

it("keeps the message while the project is connected again", async () => {
  const { connectAgain } = await start();
  type("Half a thought");
  connectAgain();
  await waitFor(() => expect(screen.queryByRole("main", { name: "Agent chat" })).toBeNull());
  await screen.findByRole("main", { name: "Agent chat" });
  expect(box().value).toBe("Half a thought");
});
