// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDisplay } from "../ipc/types";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

const drawn = vi.hoisted(() => vi.fn());
vi.mock("./Composer", async (load) => {
  const real = await load<typeof import("./Composer")>();
  const Composer = (props: Parameters<typeof real.Composer>[0]) => {
    drawn();
    return real.Composer(props);
  };
  return { ...real, Composer };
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
type Schemas = readonly EntitySchema[];

const display = (more: Partial<FieldDisplay>): FieldDisplay => ({
  ...{ short_label: null, group: null, member: null, names: null, picture: null },
  technical: false,
  ...more,
});
/** The made-up game with a look and a group of members behind each fight. */
const withParts = (schemas: Schemas): Schemas =>
  schemas.map((schema) => ({
    ...schema,
    fields: schema.fields.map((field) => {
      if (field.name === "kind")
        return { ...field, display: display({ names: "enemy_kinds", picture: "enemies" }) };
      if (field.name !== "level") return field;
      return { ...field, display: display({ group: "Party", member: 0 }) };
    }),
  }));

interface Options {
  readonly answer?: Answer;
  readonly schemas?: (schemas: Schemas) => Schemas;
  readonly editable?: boolean;
  readonly configured?: boolean;
}
async function start({
  answer = (_n, _p, usual) => usual(),
  schemas = (s) => s,
  editable = true,
  configured = true,
}: Options = {}) {
  const capabilities = ["map_view", "entity_read", "entity_edit", "byte_diff"].map((kind) => ({
    kind,
    available: kind !== "entity_edit" || editable,
    reason: null,
  }));
  const studio = createFakeStudio({ capabilities: capabilities as never, configured });
  const client: StudioClient = {
    ...studio.client,
    invokeCommand: async (name, params) => {
      const usual = async () => {
        const reply = await studio.client.invokeCommand(name, params);
        if (name !== "entity_schemas") return reply;
        const all = reply as { schemas: Schemas };
        return { ...all, schemas: schemas(all.schemas) };
      };
      return answer(name, params, usual);
    },
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  fireEvent.click(rail("Map"));
  await waitFor(() => expect(listed("MOSS WARDEN")).toBeTruthy());
  /** Sent past the app, as the agent does it. */
  const outside = async (name: string, params: Params) => {
    let made = { id: "" };
    await act(async () => {
      const all = { project_id: FAKE_PROJECT_ID, expected_revision: studio.headRev(), ...params };
      made = (await studio.client.invokeCommand(name, all)) as typeof made;
    });
    await rest();
    return made.id;
  };
  const suggest = (...edits: readonly (readonly [string, string, Params])[]) =>
    outside("entity_batch_propose", {
      edits: edits.map(([schema_id, entity_id, fields]) => ({ schema_id, entity_id, fields })),
    });
  return { ...studio, outside, suggest };
}

const rest = (ms = 40) => act(() => new Promise((done) => setTimeout(done, ms)));
const u8 = (value: number) => ({ kind: "u8", value });
const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const listed = (name: string) =>
  [...document.querySelectorAll<HTMLElement>(".crt-map-event-item")].find((each) =>
    each.textContent?.startsWith(name),
  ) as HTMLElement;
const row = () => document.querySelector<HTMLElement>(".crt-chat-picked");
const chip = () => row()?.querySelector(".crt-attachment")?.textContent?.replace(/×$/, "") ?? null;
const shows = (text: string | null) => waitFor(() => expect(chip()).toBe(text));
const box = () => screen.getByLabelText<HTMLTextAreaElement>("Message");
const write = (value: string) => fireEvent.change(box(), { target: { value } });
const send = (text: string) => {
  write(text);
  fireEvent.keyDown(box(), { key: "Enter" });
};
const canSend = () => waitFor(() => screen.getByRole("button", { name: "Send" }));
const sentWith = () =>
  [...document.querySelectorAll(".crt-chat-prompt .crt-attachment")].map((li) => li.textContent);
const starters = () => {
  const group = screen.queryByRole("group", { name: "Ideas to start from" });
  return group ? within(group).getAllByRole("button") : [];
};
const offers = () => starters().map((button) => button.textContent);

const editor = () => screen.findByRole("form", { name: "Changes to MOSS WARDEN" });
const change = (within: ReturnType<typeof inside>, label: string, value: string) =>
  fireEvent.change(within.getByRole("textbox", { name: label }), { target: { value } });
const inside = (el: HTMLElement) => within(el);
/** Picks the warden, whose editor then shows. */
async function pickWarden() {
  fireEvent.click(listed("MOSS WARDEN"));
  await shows("MOSS WARDEN · Lower Stair");
  const form = inside(await editor());
  await form.findByRole("textbox", { name: "Level" });
  return form;
}
/** Opens the last suggestion on the map. */
async function review() {
  const chat = within(screen.getByRole("main", { name: "Agent chat" }));
  await waitFor(() => chat.getByRole("button", { name: "Show on map" }));
  fireEvent.click(chat.getByRole("button", { name: "Show on map" }));
  const found = inside(await screen.findByRole("region", { name: "Review" }));
  await found.findAllByRole("textbox", { name: "Across" });
  await rest();
  return found;
}

const HEADER = "\n\nAttached records and bytes:\n";
const WARDEN =
  "- People: MOSS WARDEN, 2 across, 4 down on Lower Stair [schema_id=people entity_id=lower:1]";
const block = (...lines: readonly string[]) => HEADER + lines.join("\n");
const mine = (words: string, ids: string, values: string) =>
  `- MOSS WARDEN, with your changes: ${words} [changes_of=you ${ids} fields=${values}]`;
const PERSON = "schema_id=people entity_id=lower:1";

it("sends your unsaved changes and says so on the chip", async () => {
  const { prompts } = await start();
  const form = await pickWarden();
  change(form, "Level", "30");
  change(form, "Across", "5");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5, Level 30");
  send("Make him tougher");
  const lines = [
    WARDEN,
    mine("Across 5", PERSON, '{"x":5}'),
    mine("Level 30", "schema_id=enemies entity_id=0", '{"level":30}'),
  ];
  await waitFor(() => expect(prompts).toEqual([`Make him tougher${block(...lines)}`]));
  // They are still there, and a value that is put back is no change.
  change(form, "Across", "2");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Level 30");
  fireEvent.click(screen.getByRole("button", { name: "Discard" }));
  await shows("MOSS WARDEN · Lower Stair");
});

it("sends the changes on the suggestion under review instead of your own", async () => {
  const { prompts, suggest } = await start();
  change(await pickWarden(), "Down", "6");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Down 6");
  const id = await suggest(
    ["people", "lower:1", { x: u8(4) }],
    ["people", "lower:3", { x: u8(9) }],
  );
  const inReview = await review();
  // Yours are set aside, and what the agent suggests isn't your change.
  await shows("MOSS WARDEN · Lower Stair");
  change(inReview, "Across", "5");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5");
  // It shows one of them at a time.
  fireEvent.click(inReview.getByRole("button", { name: "Next" }));
  await inReview.findByRole("heading", { name: "People lower:3" });
  change(inReview, "Across", "8");
  // Back to what the game has, which isn't what was suggested.
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5, Person 3: Across 8");
  send("Like this");
  const of = `changes_of=suggestion suggestion_id=${id} schema_id=people`;
  const lines = [
    WARDEN,
    `- MOSS WARDEN, with your changes: Across 5 [${of} entity_id=lower:1 fields={"x":5}]`,
    `- Person 3, with your changes: Across 8 [${of} entity_id=lower:3 fields={"x":8}]`,
  ];
  await waitFor(() => expect(prompts).toEqual([`Like this${block(...lines)}`]));
  await canSend();
  fireEvent.click(screen.getByRole("button", { name: "‹ Close review" }));
  // Both are unsaved now, but only what is about whoever is picked.
  await shows("MOSS WARDEN · Lower Stair · with your changes · Down 6, on a suggestion: Across 5");
});

it("says that a value was put back while the game's own can't be read", async () => {
  let isBroken = false;
  const { prompts, suggest } = await start({
    answer: (name, _params, usual) =>
      isBroken && ["entity_get_batch", "change_preview"].includes(name)
        ? Promise.reject({ code: "INTERNAL", message: "No" })
        : usual(),
  });
  await suggest(["people", "lower:1", { x: u8(4) }]);
  const card = await review();
  isBroken = true;
  change(card, "Across", "2");
  await shows("Lower Stair · with your changes · MOSS WARDEN: Across as in the game");
  send("Go");
  await waitFor(() => expect(prompts[0]).toContain(`${PERSON} fields={"x":null}]`));
});

it("shows changes in words on the sent message, and sends exact values", async () => {
  const { prompts } = await start();
  const form = await pickWarden();
  fireEvent.click(form.getByRole("combobox", { name: "Kind" }));
  const beast = await screen.findByRole("option", { name: "Beast" });
  fireEvent.pointerDown(beast, { pointerType: "mouse" });
  fireEvent.mouseMove(beast);
  fireEvent.click(beast);
  change(form, "Name", 'A] "B\u202e');
  change(form, "Badge", "01 FF");
  await waitFor(() => expect(chip()).toContain("and 1 more"));
  expect(chip()).toBe(
    'MOSS WARDEN · Lower Stair · with your changes · Badge 01 FF, Name A "B and 1 more',
  );
  send("Go");
  await waitFor(() => expect(sentWith()).toHaveLength(3));
  expect(sentWith().slice(1)).toEqual([
    "MOSS WARDEN, with your changes: Badge 01 FF",
    'MOSS WARDEN, with your changes: Name A "B, Kind Beast',
  ]);
  expect(prompts[0]).toContain('fields={"badge":[1,255]}]');
  expect(prompts[0]).toContain('fields={"name":"A] \\"B\\u202e","kind":1}]');
});

it("sends what the chip said at Send, also when it is changed during the check", async () => {
  let release = () => {};
  const held = new Promise<void>((done) => {
    release = done;
  });
  const { prompts } = await start({
    answer: async (name, params, usual) => {
      if (name === "map_look" && params.rev === undefined) await held;
      return usual();
    },
  });
  const form = await pickWarden();
  change(form, "Across", "5");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5");
  send("Go");
  change(form, "Across", "6");
  await act(async () => release());
  await waitFor(() =>
    expect(prompts).toEqual([`Go${block(WARDEN, mine("Across 5", PERSON, '{"x":5}'))}`]),
  );
});

it.each([
  ["is saved", "changes_commit"],
  ["is rejected", "changes_reject"],
  ["is out of date", "newer"],
])("keeps the message when its suggestion %s during the check", async (_what, how) => {
  let release = () => {};
  const held = new Promise<void>((done) => {
    release = done;
  });
  const { prompts, suggest, outside } = await start({
    answer: async (name, params, usual) => {
      if (name === "map_look" && params.rev === undefined) await held;
      return usual();
    },
  });
  const proposal_id = await suggest(["people", "lower:1", { x: u8(4) }]);
  change(await review(), "Across", "5");
  await waitFor(() => expect(chip()).toContain("Across 5"));
  send("Go");
  if (how !== "newer") await outside(how, { proposal_id, reason: "No" });
  else {
    const other = await suggest(["enemies", "3", { level: u8(9) }]);
    await outside("changes_commit", { proposal_id: other });
  }
  await act(async () => release());
  await waitFor(() =>
    expect(
      screen
        .getAllByRole("alert")
        .map((el) => el.textContent)
        .join(),
    ).toContain("The suggestion you changed isn't waiting any more. Your message wasn't sent."),
  );
  expect(prompts).toEqual([]);
  expect(box().value).toBe("Go");
});

it("leaves your changes out with the chip", async () => {
  const { prompts } = await start();
  change(await pickWarden(), "Across", "5");
  await waitFor(() => expect(chip()).toContain("Across 5"));
  fireEvent.click(within(row() as HTMLElement).getByRole("button", { name: /^Leave out/ }));
  expect(chip()).toBeNull();
  send("Hello");
  await waitFor(() => expect(prompts).toEqual(["Hello"]));
});

it("sends what is changed on the map, and not what is changed in Records", async () => {
  const { prompts } = await start();
  fireEvent.click(rail("Records"));
  fireEvent.click(await screen.findByText("Moss Guard"));
  const level = await screen.findByRole("textbox", { name: "Level" });
  fireEvent.change(level, { target: { value: "77" } });
  fireEvent.click(rail("Map"));
  await waitFor(() => expect(listed("MOSS WARDEN")).toBeTruthy());
  change(await pickWarden(), "Across", "5");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5");
  send("Go");
  await waitFor(() => expect(prompts).toHaveLength(1));
  expect(prompts[0]).not.toContain("77");
});

it("doesn't draw the chat again while you type in the editor", async () => {
  await start();
  const form = await pickWarden();
  change(form, "Level", "2");
  await rest();
  drawn.mockClear();
  change(form, "Level", "29");
  await waitFor(() => expect(chip()).toContain("Level 29"));
  await rest(150);
  expect(drawn).not.toHaveBeenCalled();
});

type Edit = { schema_id: string; fields: Record<string, { value: unknown }> };
interface Previews {
  readonly records: readonly {
    readonly schema_id: string;
    readonly after: { readonly record: { readonly fields: Params } } | null;
  }[];
}
/** A fight with one hit point left has no level any more, as a member that is taken away. */
const losesLevel: Answer = async (name, params, usual) => {
  const reply = (await usual()) as Previews;
  if (name !== "change_preview") return reply;
  const isLost = (params.edits as Edit[]).some(({ fields }) => fields.hp?.value === 1);
  const records = reply.records.map((record) => {
    if (!isLost || record.schema_id !== "enemies" || !record.after) return record;
    const { level: _, ...fields } = record.after.record.fields;
    return { ...record, after: { ...record.after, record: { ...record.after.record, fields } } };
  });
  return { ...reply, records };
};

it("leaves out what the editor doesn't count as changed any more", async () => {
  const { prompts } = await start({ answer: losesLevel, schemas: withParts });
  const form = await pickWarden();
  change(form, "Level", "30");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Level 30");
  change(form, "Hit points", "1");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Hit points 1");
  expect(screen.getByText("1 change, not saved")).toBeTruthy();
  send("Go");
  await waitFor(() => expect(prompts[0]).toContain('fields={"hp":1}]'));
  expect(prompts[0]).not.toContain("level");
});

it("leaves out what was dropped from a suggestion under review", async () => {
  const { suggest } = await start({ answer: losesLevel, schemas: withParts });
  await suggest(
    ["enemies", "0", { level: u8(20), hp: { kind: "u16", value: 30 } }],
    ["people", "lower:1", { x: u8(4) }],
  );
  const card = await review();
  change(card, "Level", "31");
  await waitFor(() => expect(chip()).toContain("Level 31"));
  change(card, "Hit points", "1");
  await waitFor(() => expect(chip()).toMatch(/with your changes · MOSS WARDEN: Hit points 1$/));
});

it("asks the game nothing more for the chip", async () => {
  const asked = vi.fn();
  await start({
    answer: (name, params, usual) => {
      if (name === "change_preview") asked(JSON.stringify(params.edits));
      return usual();
    },
  });
  const form = await pickWarden();
  asked.mockClear();
  change(form, "Level", "29");
  await waitFor(() => expect(chip()).toContain("Level 29"));
  await rest(200);
  expect(asked).toHaveBeenCalledTimes(1);
});

it.each([
  ["half typed", "-"],
  ["empty", ""],
  ["refused", "250"],
])("leaves out a value that is %s, and keeps the others", async (_what, typed) => {
  const { prompts } = await start();
  const form = await pickWarden();
  change(form, "Across", "5");
  change(form, "Level", "30");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5, Level 30");
  change(form, "Level", typed);
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5");
  send("Go");
  await waitFor(() =>
    expect(prompts).toEqual([`Go${block(WARDEN, mine("Across 5", PERSON, '{"x":5}'))}`]),
  );
  change(form, "Level", "31");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 5, Level 31");
});

/** Two people here go by one name. */
const twins: Answer = async (name, _params, usual) => {
  const reply = (await usual()) as { look: { marks: { name: string }[] } };
  if (name !== "map_look") return reply;
  const marks = reply.look.marks.map((mark) =>
    mark.name.startsWith("Keeper") ? { ...mark, name: "MOSS WARDEN" } : mark,
  );
  return { ...reply, look: { ...reply.look, marks } };
};

it("says whose change it is when two people share a name", async () => {
  const { prompts, suggest } = await start({ answer: twins });
  fireEvent.click(listed("MOSS WARDEN(2, 4)"));
  await shows("MOSS WARDEN (2, 4) · Lower Stair");
  const id = await suggest(["people", "lower:2", { x: u8(4) }]);
  change(await review(), "Across", "7");
  await shows(
    "MOSS WARDEN (2, 4) · Lower Stair · with your changes · MOSS WARDEN (8, 3): Across 7",
  );
  send("Go");
  const ids = `changes_of=suggestion suggestion_id=${id} schema_id=people entity_id=lower:2`;
  const line = `- MOSS WARDEN (8, 3), with your changes: Across 7 [${ids} fields={"x":7}]`;
  await waitFor(() => expect(prompts).toEqual([`Go${block(WARDEN, line)}`]));
});

it("leaves out an adjusted suggestion about nobody who is picked", async () => {
  const { suggest } = await start();
  await pickWarden();
  await suggest(["enemies", "4", { level: u8(4) }]);
  const chat = within(screen.getByRole("main", { name: "Agent chat" }));
  await chat.findByRole("textbox", { name: "Level" });
  change(chat, "Level", "9");
  await rest(150);
  expect(chip()).toBe("MOSS WARDEN · Lower Stair");
});

/** Changes someone on the map. */
const onMap =
  (id: string, more: Params): Answer =>
  async (name, _params, usual) => {
    const reply = (await usual()) as { look: { marks: { record?: { id: string } }[] } };
    if (name !== "map_look") return reply;
    const marks = reply.look.marks.map((mark) =>
      mark.record?.id === id ? { ...mark, ...more } : mark,
    );
    return { ...reply, look: { ...reply.look, marks } };
  };

it("numbers a record that isn't on the map, but is called like someone who is", async () => {
  const { suggest } = await start({ answer: onMap("lower:3", { name: "Clay Knight" }) });
  await pickWarden();
  await suggest(["people", "lower:1", { x: u8(4) }], ["enemies", "2", { level: u8(9) }]);
  const card = await review();
  fireEvent.click(card.getByRole("button", { name: "Next" }));
  await card.findByRole("textbox", { name: "Level" });
  change(card, "Level", "10");
  await shows(
    "MOSS WARDEN · Lower Stair · with your changes · Clay Knight (record 2 in Enemies): Level 10",
  );
});

it("gives a fight that several share to whoever is picked", async () => {
  const linked = { schema_id: "enemies", id: "0" };
  const { prompts } = await start({ answer: onMap("lower:3", { linked }) });
  fireEvent.click(listed("Person 3"));
  const form = inside(await screen.findByRole("form", { name: "Changes to Person 3" }));
  await form.findByRole("textbox", { name: "Level" });
  change(form, "Level", "30");
  await shows("Person 3 · Lower Stair · with your changes · Level 30");
  send("Go");
  await waitFor(() => expect(prompts[0]).toContain("- Person 3, with your changes: Level 30 ["));
});

it("says nothing of your changes once whoever is picked is gone", async () => {
  const { prompts, suggest } = await start({
    answer: async (name, params, usual) => {
      const reply = (await usual()) as { look: { marks: { name: string }[] } };
      if (name !== "map_look" || params.rev !== undefined) return reply;
      const marks = reply.look.marks.filter((mark) => mark.name !== "MOSS WARDEN");
      return { ...reply, look: { ...reply.look, marks } };
    },
  });
  await pickWarden();
  await suggest(["people", "lower:1", { x: u8(4) }]);
  change(await review(), "Across", "7");
  await waitFor(() => expect(chip()).toContain("Across 7"));
  send("Go");
  await waitFor(() => expect(chip()).toContain("Your pick is gone, so it isn't sent"));
  expect(chip()).not.toContain("Across");
  await canSend();
  fireEvent.keyDown(box(), { key: "Enter" });
  await waitFor(() => expect(prompts).toEqual(["Go"]));
});

it("leaves out bytes that can't be read yet", async () => {
  await start();
  const form = await pickWarden();
  change(form, "Badge", "01 FF");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Badge 01 FF");
  change(form, "Badge", "01 F");
  await shows("MOSS WARDEN · Lower Stair");
});

const cards = () => within(screen.getByRole("main", { name: "Agent chat" }));

it("sends a suggestion that you adjusted on its card, next to your own changes", async () => {
  const { prompts, suggest } = await start();
  change(await pickWarden(), "Down", "6");
  const id = await suggest(["enemies", "0", { level: u8(20) }]);
  await cards().findByRole("textbox", { name: "Level" });
  await shows("MOSS WARDEN · Lower Stair · with your changes · Down 6");
  change(cards(), "Level", "21");
  await shows("MOSS WARDEN · Lower Stair · with your changes · Down 6, on a suggestion: Level 21");
  send("Go");
  const fight = "schema_id=enemies entity_id=0";
  const lines = [
    WARDEN,
    mine("Down 6", PERSON, '{"y":6}'),
    `- MOSS WARDEN, with your changes to a suggestion: Level 21 [changes_of=suggestion suggestion_id=${id} ${fight} fields={"level":21}]`,
  ];
  await waitFor(() => expect(prompts).toEqual([`Go${block(...lines)}`]));
});

it.each([
  ["only your own", ["Across", "Down", "Sight"], [], "Across 5, Down 5 and 1 more"],
  ["only on a suggestion", [], ["Level"], "on a suggestion: Level 21"],
  [
    "only on a suggestion, and more",
    [],
    ["Name", "Level", "Hit points"],
    "on a suggestion: Name 21, on a suggestion: Level 21 and 1 more on a suggestion",
  ],
  ["both", ["Across", "Down"], ["Level"], "Across 5, Down 5 and 1 more on a suggestion"],
  [
    "both, with more of each",
    ["Across", "Down", "Sight"],
    ["Level", "Hit points"],
    "Across 5, Down 5 and 3 more, 2 on a suggestion",
  ],
])("says on the chip what is on a suggestion: %s", async (_what, own, theirs, words) => {
  const { suggest } = await start();
  const form = await pickWarden();
  const hp = { kind: "u16", value: 30 };
  await suggest(["enemies", "0", { name: { kind: "text", value: "Fern" }, level: u8(20), hp }]);
  await cards().findByRole("textbox", { name: "Level" });
  for (const label of own) change(form, label, "5");
  for (const label of theirs) change(cards(), label, "21");
  await shows(`MOSS WARDEN · Lower Stair · with your changes · ${words}`);
});

it("sends only what is on the suggestion under review, and not on another", async () => {
  const { prompts, suggest } = await start();
  await pickWarden();
  await suggest(["enemies", "0", { level: u8(20) }]);
  await cards().findByRole("textbox", { name: "Level" });
  const id = await suggest(["people", "lower:1", { x: u8(4) }]);
  await cards().findByRole("textbox", { name: "Across" });
  change(cards(), "Level", "21");
  change(cards(), "Across", "7");
  await waitFor(() => expect(chip()).toMatch(/Level 21.*Across 7/));
  await review();
  await shows("MOSS WARDEN · Lower Stair · with your changes · Across 7");
  send("Go");
  const ids = `changes_of=suggestion suggestion_id=${id} ${PERSON} fields={"x":7}`;
  const line = `- MOSS WARDEN, with your changes: Across 7 [${ids}]`;
  await waitFor(() => expect(prompts).toEqual([`Go${block(WARDEN, line)}`]));
});

it("asks the game nothing more for an adjusted suggestion", async () => {
  const asked = vi.fn();
  const { suggest } = await start({
    answer: (name, _params, usual) => {
      if (name === "change_preview") asked();
      return usual();
    },
  });
  await pickWarden();
  await suggest(["enemies", "0", { level: u8(20) }]);
  await cards().findByRole("textbox", { name: "Level" });
  await rest(150);
  asked.mockClear();
  change(cards(), "Level", "21");
  await waitFor(() => expect(chip()).toContain("Level 21"));
  await rest(200);
  // Once for the card and the map together.
  expect(asked).toHaveBeenCalledTimes(1);
});

it("leaves out what is half typed on a suggestion's card", async () => {
  const { suggest } = await start();
  await pickWarden();
  await suggest(["enemies", "0", { level: u8(20) }]);
  await cards().findByRole("textbox", { name: "Level" });
  change(cards(), "Level", "21");
  await shows("MOSS WARDEN · Lower Stair · with your changes · on a suggestion: Level 21");
  change(cards(), "Level", "");
  await shows("MOSS WARDEN · Lower Stair");
  change(cards(), "Level", "22");
  await shows("MOSS WARDEN · Lower Stair · with your changes · on a suggestion: Level 22");
});

it("leaves out an adjusted suggestion that can't be saved any more", async () => {
  const { suggest, outside } = await start();
  await pickWarden();
  await suggest(["enemies", "0", { level: u8(20) }]);
  await cards().findByRole("textbox", { name: "Level" });
  change(cards(), "Level", "21");
  await waitFor(() => expect(chip()).toContain("Level 21"));
  // Saves something else, so the suggestion was made for an older version.
  const other = await suggest(["enemies", "3", { level: u8(9) }]);
  await outside("changes_commit", { proposal_id: other });
  await shows("MOSS WARDEN · Lower Stair");
});

it("calls a value what the editor calls it", async () => {
  await start();
  const form = await pickWarden();
  const kind = () => form.getByRole("combobox", { name: "Kind" });
  fireEvent.click(kind());
  const guard = await screen.findByRole("option", { name: "Guard (2)" });
  fireEvent.pointerDown(guard, { pointerType: "mouse" });
  fireEvent.mouseMove(guard);
  fireEvent.click(guard);
  await waitFor(() => expect(chip()).toContain("Kind"));
  await rest(200);
  expect(chip()).toBe(`MOSS WARDEN · Lower Stair · with your changes · Kind ${kind().textContent}`);
});

it("offers Move, Change how … looks and Change …'s party, and only fills the box", async () => {
  const { prompts } = await start({ schemas: withParts });
  expect(offers()).toEqual(["Explore changes", "Show records", "Suggest a change"]);
  fireEvent.click(listed("MOSS WARDEN"));
  await waitFor(() =>
    expect(offers()).toEqual([
      "Move MOSS WARDEN…",
      "Change how MOSS WARDEN looks…",
      "Change MOSS WARDEN's party…",
    ]),
  );
  fireEvent.click(starters()[2] as HTMLElement);
  expect(box().value).toBe("Change MOSS WARDEN's party ");
  expect(document.activeElement).toBe(box());
  expect(starters()).toEqual([]);
  await rest();
  expect(prompts).toEqual([]);
  write("");
  await waitFor(() => expect(offers()).toHaveLength(3));
  // Also in a conversation, where the general ones aren't shown.
  send("Hello");
  await canSend();
  await waitFor(() => expect(offers()).toHaveLength(3));
  fireEvent.click(screen.getByRole("button", { name: "‹ On this map" }));
  await shows("Lower Stair");
  expect(offers()).toEqual([]);
});

it("takes the starters away once anything is typed, and keeps what is attached", async () => {
  await start({ schemas: withParts });
  fireEvent.click(listed("MOSS WARDEN"));
  await waitFor(() => expect(offers()).toHaveLength(3));
  write(" ");
  expect(offers()).toEqual([]);
  fireEvent.change(box(), { target: { value: "@0x10", selectionStart: 5 } });
  await screen.findByRole("option");
  fireEvent.keyDown(box(), { key: "Enter" });
  await waitFor(() => expect(offers()).toHaveLength(3));
  fireEvent.click(starters()[0] as HTMLElement);
  expect(box().value).toBe("Move MOSS WARDEN ");
  expect(screen.getByRole("list", { name: "Attached" }).textContent).toContain("0x00000010");
});

it.each(["Move MOSS WARDEN…", "Explore changes"])(
  "sends nothing while the Enter that chose %s is held",
  async (label) => {
    const { prompts } = await start({ schemas: withParts });
    if (label.startsWith("Move")) fireEvent.click(listed("MOSS WARDEN"));
    fireEvent.click(await screen.findByRole("button", { name: label }));
    const text = box().value;
    expect(document.activeElement).toBe(box());
    // The key is still down, and the box has the focus by now.
    for (let i = 0; i < 3; i++) fireEvent.keyDown(box(), { key: "Enter", repeat: true });
    await rest();
    expect([box().value, prompts]).toEqual([text, []]);
    fireEvent.keyDown(box(), { key: "Enter" });
    await waitFor(() => expect(prompts).toHaveLength(1));
  },
);

it("keeps the room of the starters while something is typed, so nothing jumps", async () => {
  await start({ schemas: withParts });
  fireEvent.click(listed("MOSS WARDEN"));
  send("Hello");
  await canSend();
  await waitFor(() => expect(offers()).toHaveLength(3));
  const row = document.querySelector<HTMLElement>(".crt-chat-foot .crt-chat-starters");
  write("M");
  // Out of reach, but still there.
  expect(offers()).toEqual([]);
  expect(document.querySelector(".crt-chat-foot .crt-chat-starters")).toBe(row);
  expect(row?.style.visibility).toBe("hidden");
  write("");
  expect(offers()).toHaveLength(3);
});

/** Holds back what is there today, until it is let go. */
function heldPreviews() {
  const waiting: (() => void)[] = [];
  let isHeld = false;
  const answer: Answer = async (name, _params, usual) => {
    if (name === "change_preview" && isHeld) await new Promise<void>((go) => waiting.push(go));
    return usual();
  };
  const hold = () => {
    isHeld = true;
  };
  return { answer, hold };
}

it("shows nobody's starters while those of the next one are read", async () => {
  const { answer, hold } = heldPreviews();
  await start({ answer, schemas: withParts });
  fireEvent.click(listed("MOSS WARDEN"));
  await waitFor(() => expect(offers()).toHaveLength(3));
  hold();
  fireEvent.click(screen.getByRole("button", { name: /^Person 3/ }));
  await shows("Person 3 · Lower Stair");
  expect(offers()).toEqual([]);
});

it("offers nothing when that can't be read, and nothing for a kind it doesn't know", async () => {
  let isBroken = true;
  const asked = vi.fn();
  await start({
    schemas: (all) => withParts(all).filter(({ id }) => id !== "enemies"),
    answer: (name, _params, usual) => {
      if (name !== "change_preview") return usual();
      asked();
      return isBroken ? Promise.reject({ code: "INTERNAL", message: "No" }) : usual();
    },
  });
  fireEvent.click(listed("MOSS WARDEN"));
  await rest(150);
  expect(offers()).toEqual([]);
  isBroken = false;
  asked.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "‹ On this map" }));
  fireEvent.click(listed("MOSS WARDEN"));
  await waitFor(() => expect(offers()).toEqual(["Move MOSS WARDEN…"]));
  await rest(150);
  // The editor leaves that kind out as well, so it is one question.
  expect(asked).toHaveBeenCalledTimes(1);
});

it("brings a starter into view when the keyboard reaches it", async () => {
  const seen = vi.fn();
  await start({ schemas: withParts });
  const last = starters().at(-1) as HTMLElement;
  last.scrollIntoView = seen;
  act(() => last.focus());
  expect(seen).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
});

it("offers nothing for a door", async () => {
  await start({ schemas: withParts });
  fireEvent.click(listed("Door"));
  await shows("5 across, 7 down · Lower Stair");
  await rest(100);
  expect(offers()).toEqual([]);
});

it("goes back to the general starters once the pick is left out", async () => {
  await start({ schemas: withParts });
  fireEvent.click(listed("Door"));
  await shows("5 across, 7 down · Lower Stair");
  fireEvent.click(within(row() as HTMLElement).getByRole("button", { name: /^Leave out/ }));
  expect(offers()).toEqual(["Explore changes", "Show records", "Suggest a change"]);
});

it("leaves out a starter for what can't be changed", async () => {
  const fixed = (schemas: Schemas) =>
    withParts(schemas).map((schema) => ({
      ...schema,
      fields: schema.fields.map((field) =>
        ["y", "kind"].includes(field.name)
          ? { ...field, constraints: { ...field.constraints, readonly: true } }
          : field,
      ),
    }));
  await start({ schemas: fixed });
  fireEvent.click(listed("MOSS WARDEN"));
  await waitFor(() => expect(offers()).toEqual(["Change MOSS WARDEN's party…"]));
});

it.each([
  ["nothing in the game can be changed", { editable: false }],
  ["the built-in agent isn't set up", { configured: false }],
])("offers nothing when %s", async (_why, options) => {
  await start({ schemas: withParts, ...options });
  fireEvent.click(listed("MOSS WARDEN"));
  await editor();
  await rest(100);
  expect(offers()).toEqual([]);
});
