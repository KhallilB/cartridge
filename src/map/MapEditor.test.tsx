// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { flushSync } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { stubStageSize } from "../testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

beforeEach(() => {
  window.innerWidth = 1440;
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  stubStageSize(400, 300);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Params = Record<string, unknown>;
type Usual = () => Promise<unknown>;
type Answer = (name: string, params: Params, usual: Usual) => unknown;
const u8 = (value: number) => ({ kind: "u8", value });
const SAVES = ["entity_propose", "entity_batch_propose", "changes_commit", "changes_reject"];

/** The made-up game with its map open. `answer` can replace any reply. */
async function openMap(
  answer: Answer = (_n, _p, usual) => usual(),
  edit = true,
  isQuiet = () => false,
  play = false,
) {
  const kinds = ["map_view", "entity_read", "entity_edit", "byte_diff"];
  const capabilities = [...kinds, ...(play ? ["playtest"] : [])].map((kind) => ({
    kind,
    available: kind !== "entity_edit" || edit,
    reason: kind === "entity_edit" && !edit ? "This build of the game is unknown" : null,
  }));
  const studio = createFakeStudio({ capabilities: capabilities as never });
  const sent: [string, Params][] = [];
  const client: StudioClient = {
    ...studio.client,
    subscribeStudioEvents: (onEvent, ...rest) =>
      studio.client.subscribeStudioEvents(
        (event) => {
          if (!isQuiet()) onEvent(event);
        },
        ...rest,
      ),
    invokeCommand: async (name, params) => {
      if (SAVES.includes(name)) sent.push([name, params]);
      return answer(name, params, () => studio.client.invokeCommand(name, params));
    },
  };
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  await screen.findByRole("main", { name: "Agent chat" });
  fireEvent.click(rail("Map"));
  await row(/MOSS WARDEN/);
  /** Someone else saves these fields as a new version. */
  const saveElsewhere = async (schema_id: string, entity_id: string, fields: object) => {
    const project_id = FAKE_PROJECT_ID;
    const target = { project_id, schema_id, entity_id, expected_revision: studio.headRev() };
    const staged = await studio.client.invokeCommand("entity_propose", { ...target, fields });
    const { id } = staged as { id: string };
    await act(async () => {
      await studio.client.invokeCommand("changes_commit", { project_id, proposal_id: id });
    });
  };
  return { ...studio, sent, saveElsewhere, names: () => sent.map(([name]) => name) };
}

const rail = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const row = (name: RegExp) =>
  waitFor(() => {
    const found = sidebar()
      .getAllByRole("button", { name })
      .find((button) => button.matches(".crt-map-event-item"));
    if (!found) throw new Error(`no row for ${name}`);
    return found;
  });
/** On the map, where others can be picked while someone is. */
const mark = (name: string) =>
  document.querySelector(`.crt-map-mark[aria-label^="${name}"]`) as HTMLElement;
const pickedName = () => document.querySelector(".crt-map-picked h3")?.textContent;
const part = (name: "On the map" | "In battle") => screen.findByRole("region", { name });
const box = async (block: "On the map" | "In battle", name: string) =>
  within(await part(block)).findByRole<HTMLInputElement>("textbox", { name });
async function type(block: "On the map" | "In battle", name: string, value: string) {
  const input = await box(block, name);
  input.focus();
  fireEvent.change(input, { target: { value } });
}
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
/** Off for a moment, but still able to hold focus. */
const isOff = (name: string) => button(name).getAttribute("aria-disabled") === "true";
/** Whoever is picked, with what goes with them. */
const sidebar = () => within(document.querySelector(".crt-map-sidebar") as HTMLElement);
const questions = () => screen.queryAllByRole("dialog", { name: /^(Discard|Save a new)/ });
const noQuestion = () => waitFor(() => expect(questions()).toEqual([]));
const says = (text: string) => screen.findByText(text, { selector: "output" });
async function pick(name = /MOSS WARDEN/) {
  fireEvent.click(await row(name));
  await part("On the map");
}
async function save() {
  const control = await waitFor(() => {
    const saveButton = sidebar().getByRole<HTMLButtonElement>("button", { name: "Save" });
    expect(saveButton.disabled).toBe(false);
    expect(saveButton.getAttribute("aria-disabled")).not.toBe("true");
    return saveButton;
  });
  act(() => control.focus());
  fireEvent.click(control);
}
const versionShown = () => document.querySelector(".crt-map-zoom span")?.textContent?.split(" ")[0];
const hold = () => {
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { held, release: () => act(async () => release()) };
};
/** Says that whoever is on Hold shares the fight of MOSS WARDEN. */
const TWO_FIGHTERS = ["lower:1", "hold:1"].map((id) => ({ schema_id: "people", id }));
const withShared =
  (records = TWO_FIGHTERS): Answer =>
  async (name, _params, usual) => {
    const reply = (await usual()) as { records: Record<string, unknown>[] };
    if (name !== "change_preview") return reply;
    const shared = { text: "Also changes 1 other person", records };
    const say = (view: unknown) => view && { ...(view as object), shared };
    return {
      ...reply,
      records: reply.records.map((record) =>
        record.schema_id === "enemies"
          ? { ...record, before: say(record.before), after: say(record.after) }
          : record,
      ),
    };
  };
/** From version 1 on, this game can't do that any more. */
const losing =
  (lost: string): Answer =>
  async (name, _params, usual) => {
    type Can = { readonly kind: string };
    const reply = (await usual()) as { project: { head_rev: number }; capabilities: Can[] };
    if (name !== "project_get" || reply.project.head_rev === 0) return reply;
    const off = { available: false, reason: "This version can't" };
    const capabilities = reply.capabilities.map((c) => (c.kind === lost ? { ...c, ...off } : c));
    return { ...reply, capabilities };
  };
const PERSON = { schema_id: "people", entity_id: "lower:1" };
const FIGHT = { schema_id: "enemies", entity_id: "0" };

describe("Editing whoever is picked", () => {
  it("shows On the map and In battle for a trainer, and only the first for anyone else", async () => {
    await openMap();
    const before = document.activeElement;
    await pick();
    expect((await box("On the map", "Sight")).value).toBe("4");
    expect((await box("In battle", "Level")).value).toBe("8");
    // Only focus that was on the list has to move.
    expect(document.activeElement).toBe(before);
    await says("No changes");
    fireEvent.click(mark("Person 3"));
    await waitFor(async () => expect((await box("On the map", "Across")).value).toBe("8"));
    expect(screen.queryByRole("region", { name: "In battle" })).toBeNull();
    expect(screen.queryByText(/fight/)).toBeNull();
  });

  it("asks for both records at once, also when nothing has changed", async () => {
    const { calls } = await openMap();
    await pick();
    const asked = calls.filter(([name]) => name === "change_preview").map(([, { edits }]) => edits);
    expect(asked).toEqual([
      [
        { ...PERSON, fields: {} },
        { ...FIGHT, fields: {} },
      ],
    ]);
  });

  it("says a person's fight can't be read in place of In battle", async () => {
    await openMap();
    await pick(/Keeper/);
    const said = screen.getAllByText("This person's fight can't be read");
    expect(said).toHaveLength(1);
    expect((await part("On the map")).contains(said[0] as HTMLElement)).toBe(false);
    expect(screen.queryByRole("region", { name: "In battle" })).toBeNull();
    // They can still be changed. Without anything to look out for there is no fight to miss.
    await type("On the map", "Sight", "0");
    await waitFor(() => expect(screen.queryByText(/fight can't be read/)).toBeNull());
  });

  it("shows what is there today for a door", async () => {
    await openMap();
    fireEvent.click(await row(/^Door/));
    expect(await screen.findByText(/Doors can't be changed yet/)).toBeTruthy();
    expect(screen.queryByRole("region", { name: "On the map" })).toBeNull();
  });

  it("a value put back to what it was is not a change", async () => {
    await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await type("On the map", "Sight", "4");
    await says("No changes");
    fireEvent.click(mark("Person 3"));
    expect(questions()).toEqual([]);
    expect(pickedName()).toBe("Person 3");
  });

  it("can't be edited when the game can't be, and says why", async () => {
    await openMap(undefined, false);
    await pick();
    expect(screen.getByText("Can't be changed.").closest("[role=status]")?.textContent).toContain(
      "This build of the game is unknown",
    );
    expect((await box("On the map", "Sight")).readOnly).toBe(true);
    expect((await box("In battle", "Level")).readOnly).toBe(true);
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
  });

  it("says why it can't be saved, and that the record can't be read", async () => {
    let broken = false;
    await openMap((name, _params, usual) => {
      if (name === "change_preview" && broken) throw { code: "CODEC", message: "damaged" };
      return usual();
    });
    await pick();
    await type("In battle", "Level", "0");
    const why = await screen.findByText("Can't be saved.");
    expect(why.closest("[role=status]")?.textContent).toMatch(/Level: Must be 1 to 100/i);
    expect(button("Save").disabled).toBe(true);
    button("Discard").focus();
    fireEvent.click(button("Discard"));
    await says("No changes");
    expect((await box("In battle", "Level")).value).toBe("8");
    broken = true;
    fireEvent.click(mark("Person 3"));
    const alert = await screen.findByText("This record can't be read.");
    expect(alert.closest("[role=alert]")?.textContent).toContain("damaged");
  });
});

describe("Saving", () => {
  it("saves both records as one version", async () => {
    const { sent, names, headRev } = await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await type("In battle", "Level", "20");
    await says("2 changes, not saved");
    await save();
    expect(await screen.findByText("Saved as v1")).toBeTruthy();
    expect(screen.getByText("2 changes to MOSS WARDEN.")).toBeTruthy();
    expect(names()).toEqual(["entity_batch_propose", "changes_commit"]);
    expect(sent[0]?.[1]).toMatchObject({
      expected_revision: 0,
      edits: [
        { ...PERSON, fields: { sight: u8(6) } },
        { ...FIGHT, fields: { level: u8(20) } },
      ],
    });
    expect(headRev()).toBe(1);
    await says("No changes");
    await waitFor(() => expect(versionShown()).toBe("v1"));
    expect((await box("On the map", "Sight")).value).toBe("6");
    expect((await box("In battle", "Level")).value).toBe("20");
    // The pressed button is gone, and the count took its place.
    await waitFor(() => expect(document.activeElement).toBe(screen.getByText("No changes")));
    fireEvent.click(mark("Person 3"));
    expect(questions()).toEqual([]);
  });

  it.each(["saved", "refused"])("fills the map and the values when they are %s", async (end) => {
    const fills = vi.fn(() => ({ addColorStop: () => {} }));
    const context = new Proxy({ createLinearGradient: fills } as object, {
      get: (known, name) => Reflect.get(known, name) ?? (() => {}),
    });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
      (kind: string) => (kind === "2d" ? context : null) as never,
    );
    await openMap((name, _params, usual) => {
      if (name === "changes_commit" && end === "refused")
        throw { code: "INTERNAL", message: "disk full" };
      return usual();
    });
    await pick();
    fills.mockClear();
    await type("On the map", "Across", "5");
    await save();
    const said = end === "saved" ? "Saved as v1" : "Not saved.";
    await screen.findByText(said);
    const fresh = () => document.querySelectorAll(".crt-map-block [data-fresh]").length;
    if (end === "saved") {
      await waitFor(() => expect([fills.mock.calls.length > 0, fresh() > 0]).toEqual([true, true]));
      // Nothing waits for it.
      expect((await box("On the map", "Across")).readOnly).toBe(false);
    } else {
      await act(() => new Promise((done) => setTimeout(done, 100)));
      expect([fills.mock.calls, fresh()]).toEqual([[], 0]);
    }
  });

  it("saves with Enter from a value", async () => {
    const { names } = await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await waitFor(() => expect(button("Save").disabled).toBe(false));
    // What a browser does for Enter in a field, which needs the button to belong to the form.
    const { form } = await box("On the map", "Sight");
    expect(form?.contains(button("Save")) || button("Save").form === form).toBe(true);
    act(() => form?.requestSubmit(button("Save")));
    await screen.findByText("Saved as v1");
    expect(names()).toEqual(["entity_propose", "changes_commit"]);
  });

  it("never scrolls Discard and Save, or covers a value with them", async () => {
    await openMap();
    await pick();
    await type("In battle", "Level", "0");
    const why = await screen.findByText("Can't be saved.");
    const scrolls = (await box("In battle", "Level")).closest(".crt-map-scroll");
    expect(scrolls).toBeTruthy();
    for (const part of [why, button("Discard"), button("Save")])
      expect(scrolls?.contains(part)).toBe(false);
  });

  it.each(["saved", "refused"])("keeps focus on Save until it is %s", async (end) => {
    const gate = hold();
    await openMap(async (name, _params, usual) => {
      if (name !== "changes_commit") return usual();
      await gate.held;
      if (end === "refused") throw { code: "INTERNAL", message: "disk full" };
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    await waitFor(() => expect(isOff("Save")).toBe(true));
    // A browser takes the focus away from a button that is really disabled. jsdom doesn't.
    expect([document.activeElement, button("Save").disabled]).toEqual([button("Save"), false]);
    fireEvent.click(button("Save"));
    // Escape is for the editor, and not for the panel around it.
    fireEvent.keyDown(button("Save"), { key: "Escape" });
    expect(document.getElementById("ws-drawer")?.hidden).toBe(false);
    fireEvent.click(mark("MOSS WARDEN"));
    await gate.release();
    if (end === "refused") {
      await screen.findByText("Not saved.");
      await waitFor(() => expect(isOff("Save")).toBe(false));
      expect(document.activeElement).toBe(button("Save"));
    } else await waitFor(() => expect(document.activeElement?.textContent).toBe("No changes"));
  });

  it.each(["Save", "Discard"])(
    "goes back with Escape from a locked %s once it is saved",
    async (on) => {
      const gate = hold();
      await openMap(async (name, _params, usual) => {
        if (name === "changes_commit") await gate.held;
        return usual();
      });
      await pick();
      await type("On the map", "Sight", "6");
      await save();
      await waitFor(() => expect(isOff(on)).toBe(true));
      button(on).focus();
      fireEvent.keyDown(button(on), { key: "Escape" });
      expect(pickedName()).toBe("MOSS WARDEN");
      await gate.release();
      await waitFor(() => expect(pickedName()).toBeUndefined());
      expect([questions(), document.getElementById("ws-drawer")?.hidden]).toEqual([[], false]);
    },
  );

  it("can't discard what is on its way", async () => {
    const gate = hold();
    await openMap(async (name, _params, usual) => {
      if (name !== "changes_commit") return usual();
      await gate.held;
      throw { code: "INTERNAL", message: "disk full" };
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    await waitFor(() => expect(isOff("Save")).toBe(true));
    fireEvent.click(button("Discard"));
    await gate.release();
    await screen.findByText("Not saved.");
    await says("1 change, not saved");
    expect((await box("On the map", "Sight")).value).toBe("6");
  });

  it("never shows the old values between saving and reading the new version", async () => {
    const gate = hold();
    await openMap(async (name, params, usual) => {
      if (name === "change_preview" && params.rev === 1) await gate.held;
      return usual();
    });
    await pick();
    await type("In battle", "Level", "20");
    await save();
    await screen.findByText("Saved as v1");
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("Updating…");
    expect((await box("In battle", "Level")).value).toBe("20");
    // Nothing typed now would be about the version on screen.
    expect((await box("In battle", "Level")).readOnly).toBe(true);
    await gate.release();
    await says("No changes");
    expect((await box("In battle", "Level")).value).toBe("20");
  });

  it("saves neither when one is refused, and keeps your changes", async () => {
    const { names, headRev } = await openMap((name, _params, usual) => {
      if (name === "entity_batch_propose")
        throw { code: "INVALID_PARAMS", message: "Level: this one can't change" };
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "6");
    await type("In battle", "Level", "20");
    await save();
    const why = await screen.findByText("Not saved.");
    expect(why.closest("[role=alert]")?.textContent).toContain("Level: this one can't change");
    expect(names()).toEqual(["entity_batch_propose"]);
    expect(headRev()).toBe(0);
    await says("2 changes, not saved");
    expect((await box("On the map", "Sight")).value).toBe("6");
    expect((await box("In battle", "Level")).value).toBe("20");
    // It says so until something changes.
    await type("In battle", "Level", "21");
    await waitFor(() => expect(screen.queryByText("Not saved.")).toBeNull());
  });

  it("doesn't leave a suggestion behind when the version it was for is gone", async () => {
    const { names, saveElsewhere } = await openMap(async (name, _params, usual) => {
      if (name === "changes_commit" && names().length === 2)
        await saveElsewhere("rooms", "0", { light: u8(9) });
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    const why = await screen.findByText("Not saved.");
    expect(why.closest("[role=alert]")?.textContent).toContain("The game changed in the meantime.");
    expect(names()).toEqual(["entity_propose", "changes_commit", "changes_reject"]);
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("1 change, not saved");
    await save();
    expect(await screen.findByText("Saved as v2")).toBeTruthy();
  });

  it("saves one record without the other when only one changed", async () => {
    const { sent, names } = await openMap();
    await pick();
    await type("In battle", "Level", "20");
    await save();
    await screen.findByText("Saved as v1");
    expect(names()).toEqual(["entity_propose", "changes_commit"]);
    expect(sent[0]?.[1]).toMatchObject({ ...FIGHT, fields: { level: u8(20) } });
  });

  it("saves only what After shows", async () => {
    const gate = hold();
    const { names, sent } = await openMap(async (name, params, usual) => {
      const isLast = JSON.stringify(params).includes('"value":21');
      if (name === "change_preview" && isLast) await gate.held;
      return usual();
    });
    await pick();
    await type("In battle", "Level", "20");
    await within(await part("In battle")).findByText("Lv 20");
    await type("In battle", "Level", "21");
    await save();
    await act(() => new Promise((done) => setTimeout(done, 150)));
    // After still shows 20, so nothing is sent yet.
    expect(names()).toEqual([]);
    expect((await box("In battle", "Level")).readOnly).toBe(true);
    await gate.release();
    await screen.findByText("Saved as v1");
    expect(sent[0]?.[1]).toMatchObject({ fields: { level: u8(21) } });
  });

  it("saves nothing when a new version comes in before After is shown", async () => {
    const gate = hold();
    const { names, saveElsewhere } = await openMap(async (name, params, usual) => {
      const isLast = JSON.stringify(params).includes('"value":21');
      if (name === "change_preview" && isLast && params.rev === 0) await gate.held;
      return usual();
    });
    await pick();
    await type("In battle", "Level", "21");
    await save();
    await saveElsewhere("enemies", "0", { hp: { kind: "u16", value: 500 } });
    await gate.release();
    expect(await screen.findByText("Not saved.")).toBeTruthy();
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("1 change, not saved");
    expect(names()).toEqual([]);
    expect((await box("In battle", "Hit points")).value).toBe("500");
  });

  it("doesn't ask about what is saved while the new version is read", async () => {
    const gate = hold();
    await openMap(async (name, params, usual) => {
      if (name === "change_preview" && params.rev === 1) await gate.held;
      return usual();
    });
    await pick();
    await type("In battle", "Level", "20");
    await save();
    await screen.findByText("Saved as v1");
    fireEvent.click(mark("Person 3"));
    expect(questions()).toEqual([]);
    expect(pickedName()).toBe("Person 3");
    await gate.release();
  });

  it("doesn't save a value that another change removes", async () => {
    type Reply = { schemas: { id: string; fields: { name: string; display?: object }[] }[] };
    type Edit = { schema_id: string; fields: Record<string, { value: number }> };
    const { sent } = await openMap(async (name, params, usual) => {
      if (name === "entity_schemas") {
        const { schemas } = (await usual()) as Reply;
        const display = { short_label: null, group: null, names: null, picture: null };
        const member = 0;
        const mark = (field: { name: string }) =>
          field.name === "hp"
            ? { ...field, display: { ...display, technical: false, member } }
            : field;
        return {
          ...((await usual()) as Reply),
          schemas: schemas.map((s) => ({ ...s, fields: s.fields.map(mark) })),
        };
      }
      const reply = await usual();
      const [, fight] = (params.edits as Edit[] | undefined) ?? [];
      // Below level 5 this one has no hit points to change.
      if (name !== "change_preview" || !((fight?.fields.level?.value ?? 9) < 5)) return reply;
      const { records, ...rest } = reply as {
        records: { after: { record: { fields: Record<string, unknown> } } | null }[];
      };
      const [person, last] = records as [(typeof records)[0], (typeof records)[0]];
      if (fight?.fields.hp)
        return { ...rest, records: [person, { ...last, after: null, error: "Hit points: gone" }] };
      if (last.after) {
        const { hp: _, ...left } = last.after.record.fields;
        last.after = { ...last.after, record: { ...last.after.record, fields: left } };
      }
      return { ...rest, records };
    });
    await pick();
    await type("In battle", "Hit points", "50");
    await type("In battle", "Level", "3");
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Hit points" })).toBeNull());
    await says("1 change, not saved");
    await save();
    await screen.findByText("Saved as v1");
    expect(sent[0]?.[1].fields).toEqual({ level: u8(3) });
    await says("No changes");
  });

  const STILL_SAVING =
    "Your changes on the map are still being saved. If that fails, leaving now loses them.";

  it.each(["is saved", "is refused"])("waits to leave until it %s", async (outcome) => {
    const gate = hold();
    const { sent } = await openMap(async (name, _params, usual) => {
      if (name !== "changes_commit") return usual();
      await gate.held;
      if (outcome === "is refused") throw { code: "INTERNAL", message: "disk full" };
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    await waitFor(() => expect(sent).toHaveLength(2));
    fireEvent.click(mark("Person 3"));
    await act(() => new Promise((done) => setTimeout(done, 100)));
    expect(questions()).toEqual([]);
    expect(pickedName()).toBe("MOSS WARDEN");
    await gate.release();
    if (outcome === "is saved") {
      // At once, and not when it would have stopped waiting.
      await waitFor(() => expect(pickedName()).toBe("Person 3"), { timeout: 1000 });
      expect(questions()).toEqual([]);
      await says("No changes");
      return;
    }
    const question = within(await screen.findByRole("dialog"));
    expect(question.getByText(/^Your changes on the map haven't been saved/)).toBeTruthy();
    fireEvent.click(question.getByRole("button", { name: "Keep editing" }));
    await noQuestion();
    expect(pickedName()).toBe("MOSS WARDEN");
    expect(screen.getByText("Not saved.")).toBeTruthy();
    await says("1 change, not saved");
  });

  it("keeps changes to someone else when an earlier save is answered late", async () => {
    const gate = hold();
    const { headRev, sent } = await openMap(async (name, _params, usual) => {
      if (name === "changes_commit") await gate.held;
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    await waitFor(() => expect(sent).toHaveLength(2));
    fireEvent.click(mark("Person 3"));
    // Nobody can say yet whether this loses anything, but a slow answer holds nobody up.
    const question = await screen.findByRole("dialog", {}, { timeout: 4000 });
    expect(within(question).getByText(STILL_SAVING)).toBeTruthy();
    fireEvent.click(button("Discard edits"));
    await noQuestion();
    await waitFor(async () => expect((await box("On the map", "Sight")).value).toBe("0"));
    await type("On the map", "Sight", "6");
    await gate.release();
    await waitFor(() => expect(versionShown()).toBe("v1"));
    expect(headRev()).toBe(1);
    await says("1 change, not saved");
    expect((await box("On the map", "Sight")).value).toBe("6");
    await save();
    await screen.findByText("Saved as v2");
    expect(sent[2]?.[1]).toMatchObject({ entity_id: "lower:3", fields: { sight: u8(6) } });
  });

  /** Saved, with the answer held back, and then with the new version still being read. */
  async function saveSlowly() {
    const [answer, reread] = [hold(), hold()];
    let landed = false;
    await openMap(async (name, _params, usual) => {
      if (name === "changes_commit") {
        await answer.held;
        landed = true;
      }
      if (name === "project_get" && landed) await reread.held;
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    await waitFor(() => expect(isOff("Save")).toBe(true));
    return { answer: answer.release, reread: reread.release };
  }

  it.each(["another person", "nobody, with the panel closed"])(
    "lets the last choice win after a slow save: %s",
    async (last) => {
      const { answer, reread } = await saveSlowly();
      if (last === "another person") fireEvent.click(mark("Person 3"));
      else await openRecord(/Clay Knight/);
      await answer();
      // The first choice still waits while the new version is read.
      expect(pickedName()).toBe("MOSS WARDEN");
      if (last === "another person") fireEvent.click(mark("Keeper"));
      else fireEvent.click(button("Close side panel"));
      await reread();
      await waitFor(() => expect(versionShown()).toBe("v1"));
      await act(() => new Promise((done) => setTimeout(done, 50)));
      if (last === "another person") expect(pickedName()).toMatch(/^Keeper/);
      else expect(document.getElementById("ws-drawer")?.hidden).toBe(true);
      expect(questions()).toEqual([]);
    },
  );

  it("stays with whoever is picked when they are chosen again during a slow save", async () => {
    const { answer, reread } = await saveSlowly();
    fireEvent.click(mark("Person 3"));
    fireEvent.click(mark("MOSS WARDEN"));
    await answer();
    await reread();
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("No changes");
    expect(pickedName()).toBe("MOSS WARDEN");
  });

  it("says nothing of a failed save once its changes were discarded", async () => {
    const gate = hold();
    await openMap(async (name, _params, usual) => {
      if (name !== "changes_commit") return usual();
      await gate.held;
      throw { code: "INTERNAL", message: "disk full" };
    });
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    fireEvent.click(button("Close side panel"));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await noQuestion();
    await gate.release();
    fireEvent.click(rail("Map"));
    await says("No changes");
    expect(screen.queryByText("Not saved.")).toBeNull();
    // Nor is it said about the next change.
    await type("On the map", "Sight", "7");
    await says("1 change, not saved");
    expect(screen.queryByText("Not saved.")).toBeNull();
  });

  it("asks about a record's changes, which a new version loses, but not about its own", async () => {
    const { names } = await openMap();
    await openRecord(/Lantern Bat/);
    const level = await screen.findByRole("textbox", { name: "Level" });
    fireEvent.change(level, { target: { value: "12" } });
    await says("1 change, not saved");
    fireEvent.click(rail("Map"));
    await pick();
    await type("On the map", "Sight", "6");
    await save();
    const question = within(await screen.findByRole("dialog"));
    expect(
      question.getByText("Your changes to this record haven't been saved, and this loses them."),
    ).toBeTruthy();
    fireEvent.click(question.getByRole("button", { name: "Keep editing" }));
    await noQuestion();
    expect(names()).toEqual([]);
    await save();
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await screen.findByText("Saved as v1");
    await noQuestion();
    // As after any other save here.
    const status = () => document.querySelector(".crt-map-foot output");
    await waitFor(() => expect(status()?.textContent).toBe("No changes"));
    expect(document.activeElement).toBe(status());
  });

  it("saves every edit when After can't be worked out", async () => {
    let broken = false;
    const { sent } = await openMap((name, _params, usual) => {
      if (name === "change_preview" && broken) throw { code: "INTERNAL", message: "no answer" };
      return usual();
    });
    await pick();
    await type("In battle", "Level", "20");
    await within(await part("In battle")).findByText("Lv 20");
    broken = true;
    await type("In battle", "Level", "21");
    await type("On the map", "Sight", "6");
    await screen.findAllByText(/no answer/);
    await save();
    await screen.findByText("Saved as v1");
    expect(sent[0]?.[1].edits).toEqual([
      { ...PERSON, fields: { sight: u8(6) } },
      { ...FIGHT, fields: { level: u8(21) } },
    ]);
  });
});

/** From the search over everything, which works in any tool. */
async function openRecord(name: RegExp) {
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const palette = await screen.findByRole("dialog", { name: "Find a record" });
  fireEvent.click(await within(palette).findByRole("button", { name }));
}

/** A browser draws what a key did before the same press gets to the document. jsdom doesn't. */
const drawInBetween = () => flushSync(() => {});

describe("Escape with unsaved changes", () => {
  beforeEach(() => document.body.addEventListener("keydown", drawInBetween));
  afterEach(() => document.body.removeEventListener("keydown", drawInBetween));

  const find = (selector: string) => document.querySelector(selector) as HTMLElement;
  const places: Record<string, () => HTMLElement> = {
    "a field": () => document.activeElement as HTMLElement,
    "the map": () => find(".crt-map-canvas"),
    "someone on the map": () => find(".crt-map-mark"),
    "the way back": () => button("‹ On this map"),
    "a skip button": () => find(".crt-map-skip"),
  };

  it.each(Object.keys(places))(
    "leaves the question open from %s until the next one",
    async (at) => {
      await openMap();
      await pick();
      await type("On the map", "Sight", "6");
      await says("1 change, not saved");
      const from = places[at]?.() as HTMLElement;
      from.focus();
      fireEvent.keyDown(from, { key: "Escape" });
      expect(questions()).toHaveLength(1);
      // Held down, it goes on arriving in the question.
      fireEvent.keyDown(button("Keep editing"), { key: "Escape", repeat: true });
      expect(questions()).toHaveLength(1);
      fireEvent.keyDown(button("Keep editing"), { key: "Escape" });
      await noQuestion();
      // Held down again, it doesn't ask the same once more.
      fireEvent.keyDown(from, { key: "Escape", repeat: true });
      expect(questions()).toEqual([]);
      expect(pickedName()).toBe("MOSS WARDEN");
      expect((await box("On the map", "Sight")).value).toBe("6");
      fireEvent.keyDown(from, { key: "Escape" });
      expect(questions()).toHaveLength(1);
    },
  );

  it.each(Object.keys(places))("goes one step for one press from %s", async (at) => {
    await openMap();
    await pick();
    const from = at === "a field" ? await box("On the map", "Sight") : places[at]?.();
    from?.focus();
    fireEvent.keyDown(from as HTMLElement, { key: "Escape", repeat: true });
    expect(pickedName()).toBe("MOSS WARDEN");
    fireEvent.keyDown(from as HTMLElement, { key: "Escape" });
    expect(pickedName()).toBeUndefined();
    const isOpen = () => !document.getElementById("ws-drawer")?.hidden;
    for (let i = 0; i < 3; i++)
      fireEvent.keyDown(document.activeElement as Element, { key: "Escape", repeat: true });
    expect(isOpen()).toBe(true);
    fireEvent.keyDown(document.activeElement as Element, { key: "Escape" });
    expect(isOpen()).toBe(false);
  });

  it("closes an open list of pictures first, and nothing else", async () => {
    await openMap(async (name, _params, usual) => {
      const reply = (await usual()) as { schemas: { fields: { display?: object }[] }[] };
      if (name !== "entity_schemas") return reply;
      const withPictures = (field: { display?: object }) =>
        field.display ? { ...field, display: { ...field.display, picture: "kinds" } } : field;
      const schemas = reply.schemas.map((schema) => ({
        ...schema,
        fields: schema.fields.map(withPictures),
      }));
      return { ...reply, schemas };
    });
    await pick();
    fireEvent.click(await within(await part("In battle")).findByRole("button", { name: /^Kind/ }));
    const choice = await screen.findByRole("option", { selected: true });
    choice.focus();
    fireEvent.keyDown(choice, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("option")).toBeNull());
    expect(pickedName()).toBe("MOSS WARDEN");
  });

  it.each(Object.keys(places))("is left to an input method that is composing in %s", async (at) => {
    await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    const from = places[at]?.() as HTMLElement;
    from.focus();
    // WebKit says it only with the key code, as composing has just ended there.
    for (const how of [{ isComposing: true }, { keyCode: 229 }]) {
      fireEvent.keyDown(from, { key: "Escape", ...how });
      expect(questions()).toEqual([]);
    }
    fireEvent.click(button("Discard"));
    await says("No changes");
    from.focus();
    fireEvent.keyDown(from, { key: "Escape", isComposing: true });
    expect(pickedName()).toBe("MOSS WARDEN");
    expect(document.getElementById("ws-drawer")?.hidden).toBe(false);
  });
});

describe("Leaving unsaved changes", () => {
  const WORDS = "Your changes on the map haven't been saved. Leaving now loses them.";
  const drawer = () => document.getElementById("ws-drawer") as HTMLElement;
  /** How to leave, and whether it worked. */
  const ways: Record<string, readonly [() => Promise<unknown>, () => boolean]> = {
    "the list": [
      async () => fireEvent.click(button("‹ On this map")),
      () => pickedName() === undefined,
    ],
    "another person with Tab and Enter": [
      async () => {
        mark("Person 3").focus();
        fireEvent.click(mark("Person 3"));
      },
      () => pickedName() === "Person 3",
    ],
    "another person with a click on the map": [
      async () => {
        const map = screen.getByLabelText(/^Map of/);
        // Square 8,3 at 2x, in the middle of 400 by 300.
        fireEvent.click(map, { clientX: 8 + 8.5 * 32, clientY: 22 + 3.5 * 32 });
      },
      () => pickedName()?.startsWith("Keeper") === true,
    ],
    "nobody, with Escape on the map": [
      async () => fireEvent.keyDown(screen.getByLabelText(/^Map of/), { key: "Escape" }),
      () => pickedName() === undefined,
    ],
    "nobody, with Escape in the editor": [
      async () => fireEvent.keyDown(await box("On the map", "Sight"), { key: "Escape" }),
      () => pickedName() === undefined,
    ],
    "another map": [
      async () => {
        const chooser = screen.getByRole("combobox", { name: "Map" });
        chooser.focus();
        fireEvent.input(chooser, { target: { value: "hold" }, inputType: "insertText" });
        const option = await screen.findByRole("option", { name: "Hold" });
        fireEvent.pointerDown(option);
        fireEvent.click(option);
      },
      () => screen.queryByLabelText(/^Map of Hold/) !== null,
    ],
    "the closed panel": [
      async () => fireEvent.click(button("Close side panel")),
      () => drawer().hidden,
    ],
    "the closed panel, by its shortcut": [
      async () => fireEvent.keyDown(window, { key: "b", metaKey: true }),
      () => drawer().hidden,
    ],
    "another tool": [
      async () => fireEvent.click(rail("Changes")),
      () => screen.queryByLabelText("Changes panel") !== null,
    ],
    "a record": [
      () => openRecord(/Lantern Bat/),
      () => screen.queryByRole("heading", { name: "Lantern Bat" }) !== null,
    ],
    "the person's record": [
      async () =>
        fireEvent.click(screen.getAllByRole("button", { name: "Open record" })[0] as HTMLElement),
      () => screen.queryByLabelText("Records panel") !== null,
    ],
  };

  it.each(Object.keys(ways))("asks once before %s, and keeps them unless told", async (way) => {
    const [go, isThere] = ways[way] as (typeof ways)[string];
    await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await go();
    await waitFor(() => expect(questions()).toHaveLength(1));
    expect(within(questions()[0] as HTMLElement).getByText(WORDS)).toBeTruthy();
    fireEvent.click(button("Keep editing"));
    await noQuestion();
    expect(pickedName()).toBe("MOSS WARDEN");
    expect((await box("On the map", "Sight")).value).toBe("6");
    await go();
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(isThere()).toBe(true));
    await noQuestion();
    await waitFor(() => expect(document.activeElement).not.toBe(document.body));
    if (!screen.queryByLabelText("Map panel") || drawer().hidden) {
      fireEvent.click(rail("Map"));
      expect(questions()).toEqual([]);
    }
    if (way === "another map") return;
    await waitFor(() => expect(mark("MOSS WARDEN")).toBeTruthy());
    if (pickedName() !== "MOSS WARDEN") fireEvent.click(mark("MOSS WARDEN"));
    await waitFor(async () => expect((await box("On the map", "Sight")).value).toBe("4"));
    expect(screen.getByRole("form", { name: "Changes to MOSS WARDEN" })).toBeTruthy();
    expect(sidebar().getByText("No changes")).toBeTruthy();
  });

  it("asks once before the emulator takes its place in a narrow window", async () => {
    window.innerWidth = 1024;
    await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    fireEvent.click(button("Show emulator"));
    await waitFor(() => expect(questions()).toHaveLength(1));
    expect(drawer().hidden).toBe(false);
    fireEvent.click(button("Discard edits"));
    await waitFor(() => expect(drawer().hidden).toBe(true));
    await noQuestion();
  });

  it("asks before picking someone else with unsaved changes", async () => {
    await openMap();
    await pick();
    await type("In battle", "Level", "20");
    await says("1 change, not saved");
    const other = mark("Person 3");
    other.focus();
    fireEvent.click(other);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await noQuestion();
    expect(pickedName()).toBe("Person 3");
    await waitFor(() => expect(document.activeElement).toBe(other));
    await says("No changes");
  });

  it("goes back to the list with focus on the same person, also after the question", async () => {
    await openMap();
    await pick(/Person 3/);
    const sight = await box("On the map", "Sight");
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    fireEvent.keyDown(sight, { key: "Escape" });
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await noQuestion();
    await waitFor(() => expect(document.activeElement).toBe(sight));
    fireEvent.keyDown(sight, { key: "Escape" });
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await noQuestion();
    const person = await row(/Person 3/);
    await waitFor(() => expect(document.activeElement).toBe(person));
    // From someone on the map, who is still there afterwards.
    fireEvent.click(person);
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    mark("Keeper").focus();
    fireEvent.keyDown(mark("Keeper"), { key: "Escape" });
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await noQuestion();
    await act(() => new Promise((done) => setTimeout(done, 50)));
    expect(document.activeElement).toBe(await row(/Person 3/));
  });

  it("asks once when both a record and the map have changes", async () => {
    await openMap();
    await openRecord(/Lantern Bat/);
    const level = await screen.findByRole("textbox", { name: "Level" });
    fireEvent.change(level, { target: { value: "12" } });
    await says("1 change, not saved");
    fireEvent.click(rail("Map"));
    await pick();
    await type("On the map", "Sight", "6");
    await openRecord(/Clay Knight/);
    const question = within(await screen.findByRole("dialog", { name: "Discard unsaved edits?" }));
    const words =
      "Your changes to this record and your changes on the map haven't been saved. Leaving now loses them.";
    expect(question.getByText(words)).toBeTruthy();
    fireEvent.click(question.getByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("heading", { name: "Clay Knight" })).toBeTruthy();
    await noQuestion();
  });

  it("lets no agent leave them, and asks nobody about it", async () => {
    const { emit } = await openMap();
    fireEvent.click(button("Follow agent"));
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    (document.activeElement as HTMLElement).blur();
    act(() => emit("ui.navigate", { pane: "changes", entity_type: null, entity_id: null }));
    act(() => emit("agent.focus", { entity_type: "enemies", entity_id: "2", summary: "" }));
    expect(questions()).toEqual([]);
    expect((await box("On the map", "Sight")).value).toBe("6");
    fireEvent.click(button("Discard"));
    await says("No changes");
    act(() => emit("ui.navigate", { pane: "changes", entity_type: null, entity_id: null }));
    expect(screen.getByLabelText("Changes panel")).toBeTruthy();
  });

  it("forgets half-typed text on Discard, from the footer and from the question", async () => {
    await openMap();
    await pick();
    const badge = async () => (await box("On the map", "Badge")).value;
    const before = await badge();
    await type("On the map", "Badge", "0");
    await says("1 change, not saved");
    fireEvent.click(button("Discard"));
    await says("No changes");
    expect(await badge()).toBe(before);
    fireEvent.click(mark("Person 3"));
    expect(questions()).toEqual([]);
    fireEvent.click(mark("MOSS WARDEN"));
    await type("On the map", "Badge", "0");
    await says("1 change, not saved");
    fireEvent.click(button("Close side panel"));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(drawer().hidden).toBe(true));
    await noQuestion();
    fireEvent.click(rail("Map"));
    await says("No changes");
    expect(await badge()).toBe(before);
  });

  it("asks about text that can't be read as a value yet", async () => {
    await openMap();
    await pick();
    await type("On the map", "Badge", "0");
    await says("1 change, not saved");
    expect(button("Save").disabled).toBe(true);
    fireEvent.click(mark("Person 3"));
    await waitFor(() => expect(questions()).toHaveLength(1));
  });
});

describe("A new version", () => {
  it("is read after a refused save, also when nobody told of it", async () => {
    let quiet = false;
    const { saveElsewhere, names } = await openMap(
      async (name, _params, usual) => {
        if (name === "changes_commit" && names().length === 2)
          await saveElsewhere("enemies", "0", { hp: { kind: "u16", value: 500 } });
        return usual();
      },
      true,
      () => quiet,
    );
    await pick();
    await type("On the map", "Sight", "6");
    quiet = true;
    await save();
    await screen.findByText("Not saved.");
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await waitFor(async () => expect((await box("In battle", "Hit points")).value).toBe("500"));
    await says("1 change, not saved");
  });

  it("does not ask when a new version arrives", async () => {
    const { saveElsewhere } = await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(versionShown()).toBe("v1"));
    expect(questions()).toEqual([]);
    await says("1 change, not saved");
  });

  it("keeps unsaved changes through a new version, and rereads Now", async () => {
    const { saveElsewhere, sent } = await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await type("In battle", "Level", "20");
    await says("2 changes, not saved");
    // One of the two is in the new version already.
    await saveElsewhere("enemies", "0", { level: u8(20), hp: { kind: "u16", value: 500 } });
    await waitFor(async () => expect((await box("In battle", "Hit points")).value).toBe("500"));
    await says("1 change, not saved");
    expect((await box("On the map", "Sight")).value).toBe("6");
    expect((await box("In battle", "Level")).value).toBe("20");
    // It is no change of yours any more, also when a later version lacks it.
    button("‹ On this map").focus();
    await saveElsewhere("enemies", "0", { level: u8(8) });
    await waitFor(async () => expect((await box("In battle", "Level")).value).toBe("8"));
    await says("1 change, not saved");
    await save();
    await screen.findByText("Saved as v3");
    expect(sent[0]?.[1]).toMatchObject({ ...PERSON, expected_revision: 2 });
  });

  type Mark = { linked: object | null };
  /** From version 1 on, the map has other people, or can't be read. */
  const changeMap = (change: (marks: Mark[]) => Mark[]) =>
    openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name !== "map_look" || params.rev === 0) return reply;
      const { look, ...rest } = reply as { look: { marks: Mark[] } };
      return { ...rest, look: { ...look, marks: change(look.marks) } };
    });
  const HELD = "1 change is to something the map no longer shows.";
  const heldNotice = async () =>
    (await screen.findByText("Can't be saved here.")).closest("[role=status]")?.textContent;

  it("keeps focus on Discard while a newer version is read, and near it if the person goes", async () => {
    const gate = hold();
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name !== "map_look" || params.rev === 0) return reply;
      await gate.held;
      const { look, ...rest } = reply as { look: { marks: Mark[] } };
      return params.rev === 1 ? reply : { ...rest, look: { ...look, marks: look.marks.slice(1) } };
    });
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    button("Discard").focus();
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await says("Updating…");
    expect([document.activeElement, button("Discard").disabled]).toEqual([
      button("Discard"),
      false,
    ]);
    await gate.release();
    await says("1 change, not saved");
    expect(document.activeElement).toBe(button("Discard"));
    await saveElsewhere("rooms", "0", { light: u8(8) });
    await screen.findByText("Can't be saved here.");
    expect(document.activeElement).not.toBe(document.body);
    expect(document.querySelector(".crt-map-viewer")?.contains(document.activeElement)).toBe(true);
  });

  it("says so when changes are to a record that is no longer linked", async () => {
    const other = { schema_id: "enemies", id: "1" };
    const { saveElsewhere, sent } = await changeMap(([first, ...rest]) => [
      { ...first, linked: other },
      ...rest,
    ]);
    await pick();
    await type("In battle", "Level", "20");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    expect(await heldNotice()).toContain(HELD);
    await says("1 change, not saved");
    expect((await box("In battle", "Level")).value).not.toBe("20");
    expect(button("Save").disabled).toBe(true);
    // What is on screen can still be saved, without the rest.
    await type("On the map", "Sight", "6");
    await says("2 changes, not saved");
    await save();
    await screen.findByText("Saved as v2");
    expect(sent[0]?.[1]).toMatchObject({ ...PERSON, fields: { sight: u8(6) } });
    await says("1 change, not saved");
    expect(await heldNotice()).toContain(HELD);
    fireEvent.click(button("Discard"));
    await says("No changes");
    expect(screen.queryByText("Can't be saved here.")).toBeNull();
  });

  it("forgets half-typed text for a record that is no longer linked", async () => {
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name !== "map_look" || params.rev !== 0) return reply;
      const { look, ...rest } = reply as { look: { marks: Mark[] } };
      const [first, ...others] = look.marks;
      const linked = { schema_id: "people", id: "lower:3" };
      return { ...rest, look: { ...look, marks: [{ ...first, linked }, ...others] } };
    });
    await pick();
    await type("In battle", "Badge", "0");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await screen.findByRole("textbox", { name: "Level" });
    await says("No changes");
    fireEvent.click(mark("Person 3"));
    expect(questions()).toEqual([]);
  });

  it.each([
    ["whoever is picked is gone", (marks: Mark[]) => marks.slice(1)],
    [
      "the marks can't be read",
      () => {
        throw { code: "CODEC", message: "damaged" };
      },
    ],
  ])("says so when changes are left and %s", async (_, change) => {
    const { saveElsewhere } = await changeMap(change);
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    expect(await heldNotice()).toContain(HELD);
    expect(screen.queryByRole("region", { name: "On the map" })).toBeNull();
    await says("1 change, not saved");
    expect(questions()).toEqual([]);
    button("Discard").focus();
    fireEvent.click(button("Discard"));
    await waitFor(() => expect(screen.queryByText("Can't be saved here.")).toBeNull());
    expect(document.activeElement).toBe(screen.getByRole("region", { name: "Map viewer" }));
    fireEvent.click(rail("Changes"));
    expect(questions()).toEqual([]);
  });

  type Person = Mark & { name: string; record?: { schema_id: string; id: string } };
  /** Version 1 is a saved suggestion for linked records, which isn't a change to values. */
  const saveLinked = (change: (people: Person[]) => Person[]) =>
    openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name === "map_look" && params.rev !== 0) {
        const { look, ...rest } = reply as { look: { marks: Person[] } };
        return { ...rest, look: { ...look, marks: change(look.marks) } };
      }
      if (name !== "proposal_list") return reply;
      const patches = [{ offset: 4, bytes: [1] }];
      return (reply as { expected_revision: number }[]).map((each) =>
        each.expected_revision === 0
          ? { ...each, patch_json: JSON.stringify({ kind: "byte_patches", patches }) }
          : each,
      );
    });
  /** The first one is deleted, so the next one gets their id. */
  const deleteFirst = ([first, next, ...rest]: Person[]) => [
    { ...next, record: first?.record } as Person,
    ...rest,
  ];
  const MOVED = "Not carried over.";

  it("never puts your changes on whoever has their id now, and says whose they were", async () => {
    const { saveElsewhere, names } = await saveLinked(deleteFirst);
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(pickedName()).not.toBe("MOSS WARDEN"));
    await pick(/Keeper/);
    await waitFor(async () => expect((await box("On the map", "Sight")).readOnly).toBe(false));
    expect((await box("On the map", "Sight")).value).not.toBe("6");
    await says("No changes");
    const said = (await screen.findByText(MOVED)).closest("[role=status]")?.textContent;
    expect(said).toContain("Your 1 change to MOSS WARDEN (Sight)");
    expect(names()).toEqual([]);
    // It stays until you have seen it, also when you go on.
    fireEvent.click(button("‹ On this map"));
    expect(questions()).toEqual([]);
    fireEvent.click(button("Got it"));
    expect(screen.queryByText(MOVED)).toBeNull();
    expect(document.querySelector(".crt-map-viewer")?.contains(document.activeElement)).toBe(true);
  });

  it("never leaves half-typed text for whoever has their id now", async () => {
    const { saveElsewhere } = await saveLinked(deleteFirst);
    await pick();
    await type("On the map", "Badge", "0");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    const said = (await screen.findByText(MOVED)).closest("[role=status]")?.textContent;
    expect(said).toContain("What you were typing for MOSS WARDEN");
    expect(pickedName()).toBeUndefined();
  });

  /** From version 1 on the first one is gone, and the start of the game is a checkpoint. */
  const withCheckpoint = async () => {
    const studio = await openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name !== "map_look" || params.rev === 1) return reply;
      const { look, ...rest } = reply as { look: { marks: Person[] } };
      return params.rev === 0
        ? reply
        : { ...rest, look: { ...look, marks: deleteFirst(look.marks) } };
    });
    await studio.saveElsewhere("rooms", "0", { light: u8(9) });
    const pin = { project_id: FAKE_PROJECT_ID, rev: 0, label: "The start" };
    await act(async () => {
      await studio.client.invokeCommand("checkpoint_pin", pin);
    });
    await waitFor(() => expect(versionShown()).toBe("v1"));
    return studio;
  };
  const ASKS = /someone or something else in MOSS WARDEN's place/;

  it("asks before a checkpoint is restored, and then puts nothing on someone else", async () => {
    const { calls, headRev } = await withCheckpoint();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    fireEvent.click(await screen.findByRole("button", { name: "Restore The start" }));
    expect((await screen.findByRole("dialog")).textContent).toMatch(ASKS);
    fireEvent.click(button("Keep editing"));
    await noQuestion();
    expect(calls.some(([name]) => name === "checkpoint_rewind")).toBe(false);
    fireEvent.click(button("Restore The start"));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(headRev()).toBe(2));
    const said = (await screen.findByText(MOVED)).closest("[role=status]")?.textContent;
    expect(said).toContain("Your 1 change to MOSS WARDEN (Sight)");
    expect(pickedName()).toBeUndefined();
  });

  it.each([
    ["linked records", true],
    ["values", false],
  ])("asks before a suggestion for %s is approved in the chat: %s", async (_, isLinked) => {
    const { client, headRev } = await openMap(async (name, _params, usual) => {
      const reply = await usual();
      if (name !== "proposal_list" || !isLinked) return reply;
      const what_changes = "Authoring bundle (1 resource(s): Take away a lamp)";
      const patches = [{ offset: 4, bytes: [1] }];
      const patch_json = JSON.stringify({ kind: "byte_patches", patches, what_changes });
      return (reply as object[]).map((each) => ({ ...each, patch_json }));
    });
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    const target = { project_id: FAKE_PROJECT_ID, schema_id: "rooms", entity_id: "0" };
    await act(async () => {
      const params = { ...target, expected_revision: 0, fields: { light: u8(9) } };
      await client.invokeCommand("entity_propose", params);
    });
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    const approve = await chat.findByRole<HTMLButtonElement>("button", { name: /^Approve/ });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    if (isLinked) {
      expect((await screen.findByRole("dialog")).textContent).toMatch(ASKS);
      expect(headRev()).toBe(0);
      fireEvent.click(button("Discard edits"));
    }
    await waitFor(() => expect(headRev()).toBe(1));
    expect(questions().filter((it) => !it.hasAttribute("data-closed"))).toEqual([]);
    await says("1 change, not saved");
  });

  it("puts nothing on someone else after a version no suggestion explains", async () => {
    const { client } = await withCheckpoint();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await act(async () => {
      const params = { project_id: FAKE_PROJECT_ID, checkpoint_id: "chk-1" };
      await client.invokeCommand("checkpoint_rewind", params);
    });
    expect(await screen.findByText(MOVED)).toBeTruthy();
  });

  it("keeps your changes when linked records are saved and nobody moved", async () => {
    const { saveElsewhere } = await saveLinked((people) => people);
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await waitFor(async () => expect((await box("On the map", "Sight")).value).toBe("6"));
    await says("1 change, not saved");
    expect(screen.queryByText(MOVED)).toBeNull();
  });

  it("keeps the focus on the map when whoever is picked is gone from it", async () => {
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      const reply = await usual();
      if (name !== "map_look" || params.rev !== 1) return reply;
      const { look, ...rest } = reply as { look: { marks: { name: string }[] } };
      return { ...rest, look: { ...look, marks: look.marks.slice(1) } };
    });
    await pick();
    (await box("On the map", "Sight")).focus();
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(screen.queryByRole("region", { name: "On the map" })).toBeNull());
    expect(document.activeElement).toBe(screen.getByRole("region", { name: "Map viewer" }));
  });

  it("stays on screen while a new version is read", async () => {
    const gate = hold();
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      if (name === "change_preview" && params.rev === 1) await gate.held;
      return usual();
    });
    await pick();
    await type("In battle", "Level", "20");
    await within(await part("In battle")).findByText("Lv 20");
    const input = await box("In battle", "Level");
    await saveElsewhere("enemies", "0", { hp: { kind: "u16", value: 500 } });
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("Updating…");
    // Now, After and what was typed are all still there, from one version.
    const fight = within(await part("In battle"));
    expect(fight.getByText("Lv 8")).toBeTruthy();
    expect(fight.getByText("Lv 20")).toBeTruthy();
    expect((await box("In battle", "Hit points")).value).toBe("40");
    expect(document.activeElement).toBe(input);
    await gate.release();
    await waitFor(async () => expect((await box("In battle", "Hit points")).value).toBe("500"));
    expect(await box("In battle", "Level")).toBe(input);
    expect(input.value).toBe("20");
    expect(document.activeElement).toBe(input);
  });
});

describe("Between the map and Records", () => {
  const heading = (name: string) => screen.findByRole("heading", { name });
  const openButton = async (block: "On the map" | "In battle") =>
    block === "In battle"
      ? within(await part(block)).getByRole("button", { name: "Open record" })
      : (screen.getAllByRole("button", { name: "Open record" })[0] as HTMLElement);
  /** Level 12 on another record, left unsaved in Records. */
  async function editInRecords() {
    await openRecord(/Lantern Bat/);
    fireEvent.change(await screen.findByRole("textbox", { name: "Level" }), {
      target: { value: "12" },
    });
    await says("1 change, not saved");
  }

  it("opens the person's record, and asks first if Records has unsaved changes", async () => {
    await openMap();
    await editInRecords();
    fireEvent.click(rail("Map"));
    await pick();
    await type("On the map", "Sight", "6");
    const open = await openButton("On the map");
    open.focus();
    fireEvent.click(open);
    // Both are lost, and it asks about them together.
    const question = within(await screen.findByRole("dialog", { name: "Discard unsaved edits?" }));
    expect(question.getByText(/this record and your changes on the map/)).toBeTruthy();
    fireEvent.click(question.getByRole("button", { name: "Keep editing" }));
    await noQuestion();
    expect((await box("On the map", "Sight")).value).toBe("6");
    await waitFor(() => expect(document.activeElement).toBe(open));
    fireEvent.click(open);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("form", { name: "People record" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "MOSS WARDEN" })).toBeTruthy();
    await noQuestion();
    expect(document.activeElement).not.toBe(document.body);
  });

  it("opens the record behind the person too", async () => {
    await openMap();
    await pick();
    fireEvent.click(await openButton("In battle"));
    await heading("Moss Guard");
    expect(questions()).toEqual([]);
  });

  /** Opens a person in Records, by the way there is from the map. */
  async function openPerson(name = "MOSS WARDEN") {
    if (!pickedName()) fireEvent.click(await row(new RegExp(name)));
    fireEvent.click(await openButton("On the map"));
    return screen.findByRole("button", { name: "Show on map" });
  }

  it("opens the person on the map from Records", async () => {
    await openMap();
    await openPerson("Person 3");
    fireEvent.click(rail("Map"));
    fireEvent.click(await waitFor(() => mark("MOSS WARDEN") ?? Promise.reject()));
    fireEvent.click(rail("Records"));
    // Records has changes too, which stay there, so there is nothing to ask.
    fireEvent.change(await screen.findByRole("textbox", { name: "Sight" }), {
      target: { value: "3" },
    });
    await says("1 change, not saved");
    const show = await screen.findByRole("button", { name: "Show on map" });
    show.focus();
    fireEvent.click(show);
    await waitFor(() => expect(pickedName()).toBe("Person 3"));
    expect(questions()).toEqual([]);
    await waitFor(() => expect(document.activeElement).toBe(button("‹ On this map")));
    fireEvent.click(rail("Records"));
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Sight" }).value).toBe("3");
  });

  it("opens another map to show whoever is on it", async () => {
    await openMap();
    await openRecord(/#hold:1/);
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    await waitFor(() => expect(pickedName()).toBe("MOSS WARDEN"));
    expect(screen.getByLabelText(/^Map of Hold/)).toBeTruthy();
    await waitFor(() => expect(document.activeElement).toBe(button("‹ On this map")));
  });

  it.each(["the person", "the map"])(
    "picks nobody else when %s is gone, or the marks still load",
    async (gone) => {
      const gate = hold();
      let isGone = false;
      await openMap(async (name, params, usual) => {
        const reply = (await usual()) as { items: { id: string }[]; look: { marks: object[] } };
        if (!isGone || params.map_id === "lower") return reply;
        if (name === "map_look") {
          await gate.held;
          return { ...reply, look: { ...reply.look, marks: reply.look.marks.slice(1) } };
        }
        if (gone === "the map" && name === "entity_search" && params.schema_id === "maps")
          return { ...reply, items: reply.items.filter(({ id }) => id !== "hold"), total: 1 };
        return reply;
      });
      await openRecord(/#hold:1/);
      const show = await screen.findByRole("button", { name: "Show on map" });
      isGone = true;
      fireEvent.click(show);
      await screen.findByLabelText(gone === "the map" ? /^Map of Lower/ : /^Map of Hold/);
      expect(pickedName()).toBeUndefined();
      await gate.release();
      await row(gone === "the map" ? /MOSS WARDEN/ : /^Door/);
      expect(pickedName()).toBeUndefined();
      expect(document.activeElement).not.toBe(document.body);
    },
  );

  it("offers no Show on map once maps can't be shown", async () => {
    const { saveElsewhere } = await openMap(losing("map_view"));
    await openPerson();
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(screen.queryByRole("button", { name: "Show on map" })).toBeNull());
    expect(screen.getByRole("heading", { name: "MOSS WARDEN" })).toBeTruthy();
  });

  it("offers no Show on map for a record that isn't on one", async () => {
    await openMap();
    await openRecord(/Lantern Bat/);
    await heading("Lantern Bat");
    expect(screen.queryByRole("button", { name: "Show on map" })).toBeNull();
  });
});

describe("Others who change too", () => {
  const linked = async () =>
    [...(await part("In battle")).querySelectorAll(".crt-result-said button")].map(
      (link) => link.textContent,
    );

  it("says when a change reaches others, and links to them but not to the person themselves", async () => {
    const { calls } = await openMap(withShared());
    await pick();
    expect(within(await part("In battle")).getByText("Also changes 1 other person")).toBeTruthy();
    // Both go by the name of the one fight they share.
    const other = "MOSS WARDEN, Hold, 3 across, 1 down";
    await waitFor(async () => expect(await linked()).toEqual([other]));
    await type("In battle", "Level", "20");
    await says("1 change, not saved");
    expect(await linked()).toEqual([other]);
    const go = () => fireEvent.click(button(other));
    go();
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await noQuestion();
    expect(pickedName()).toBe("MOSS WARDEN");
    go();
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByLabelText(/^Map of Hold/)).toBeTruthy();
    await waitFor(() => expect(pickedName()).toBe("MOSS WARDEN"));
    await noQuestion();
    await waitFor(() => expect(document.activeElement).toBe(button("‹ On this map")));
    // And the same way back.
    await waitFor(async () =>
      expect(await linked()).toEqual(["MOSS WARDEN, Lower Stair, 2 across, 4 down"]),
    );
    // A map is never read to find a name.
    const asked = calls.filter(([name]) => name === "change_preview");
    expect(JSON.stringify(asked)).not.toContain("maps");
  });

  it("knows whoever is picked when they are listed under another map", async () => {
    // Hold shows the people of Lower Stair, so MOSS WARDEN is there under another id.
    const listed = [
      { schema_id: "people", id: "lower:1" },
      { schema_id: "people", id: "lower:3" },
    ];
    const say = withShared(listed);
    type View = { outcome: { main: { title: { text: string } }; place: object } };
    await openMap(async (name, params, usual) => {
      const reply = (await say(name, params, usual)) as {
        records: { entity_id: string; before: View; after: View | null }[];
      };
      if (name !== "change_preview") return reply;
      const asMoss = (view: View) => ({
        ...view,
        shared: { text: "Also changes 1 other map", records: [{ schema_id: "maps", id: "lower" }] },
        outcome: {
          ...view.outcome,
          main: { ...view.outcome.main, title: { text: "MOSS WARDEN", field: null } },
          place: { ...view.outcome.place, x: 2, y: 4 },
        },
      });
      const records = reply.records.map((r) =>
        r.entity_id === "hold:1" ? { ...r, before: asMoss(r.before) } : r,
      );
      return { ...reply, records };
    });
    await openRecord(/#hold:1/);
    fireEvent.click(await screen.findByRole("button", { name: "Show on map" }));
    await waitFor(async () =>
      expect(await linked()).toEqual(["Person 3, Lower Stair, 8 across, 3 down"]),
    );
  });

  it("links to nobody when they can't be read, and still says so", async () => {
    const say = withShared();
    await openMap((name, params, usual) => {
      const { edits } = params as { edits?: { entity_id: string }[] };
      if (name === "change_preview" && edits?.some(({ entity_id }) => entity_id === "hold:1"))
        throw { code: "CODEC", message: "damaged" };
      return say(name, params, usual);
    });
    await pick();
    expect(within(await part("In battle")).getByText("Also changes 1 other person")).toBeTruthy();
    await act(() => new Promise((done) => setTimeout(done, 100)));
    expect(await linked()).toEqual([]);
  });
});

describe("Loading what was saved", () => {
  const RESTARTS = "This restarts from the last in-game save.";
  const offer = () => sidebar().queryByRole("button", { name: "Load this version" });
  async function saveSight(value: string) {
    await type("On the map", "Sight", value);
    await save();
  }
  async function start(play = true, answer?: Answer) {
    const studio = await openMap(answer, true, undefined, play);
    if (play) {
      const game = within(document.getElementById("ws-dock") as HTMLElement);
      fireEvent.click(await game.findByRole("button", { name: "Play" }));
      await waitFor(() => expect(studio.runningRev()).toBe(0));
    }
    await pick();
    return studio;
  }

  it("offers Load this version until it is loaded, and says it restarts from the last in-game save", async () => {
    const { runningRev } = await start();
    expect(offer()).toBeNull();
    await saveSight("6");
    await waitFor(() => expect(offer()).toBeTruthy());
    expect(sidebar().getByText("Saved as v1")).toBeTruthy();
    expect(sidebar().getByText(RESTARTS)).toBeTruthy();
    offer()?.focus();
    fireEvent.click(offer() as HTMLElement);
    await waitFor(() => expect(offer()).toBeNull());
    expect(runningRev()).toBe(1);
    expect(sidebar().queryByText(RESTARTS)).toBeNull();
    expect(sidebar().getByText("No changes")).toBeTruthy();
    // The game takes it, to be played.
    expect(document.activeElement).not.toBe(document.body);
  });

  it("offers nothing to load while there is something newer to save, and then loads that", async () => {
    const { runningRev } = await start();
    await saveSight("6");
    await waitFor(() => expect(offer()).toBeTruthy());
    await type("On the map", "Sight", "7");
    await says("1 change, not saved");
    expect(offer()).toBeNull();
    await save();
    await waitFor(() => expect(offer()).toBeTruthy());
    expect(sidebar().getByText("Saved as v2")).toBeTruthy();
    fireEvent.click(offer() as HTMLElement);
    await waitFor(() => expect(offer()).toBeNull());
    expect(runningRev()).toBe(2);
  });

  it("offers nothing to load once someone saves a later version, which it would load", async () => {
    const { saveElsewhere } = await start();
    await saveSight("5");
    await waitFor(() => expect(offer()).toBeTruthy());
    offer()?.focus();
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(versionShown()).toBe("v2"));
    await says("No changes");
    expect(offer()).toBeNull();
    expect(document.activeElement).toBe(sidebar().getByText("No changes"));
  });

  it("offers nothing to load where the game can't be played", async () => {
    await start(false);
    await saveSight("6");
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("No changes");
    expect(offer()).toBeNull();
    expect(sidebar().queryByText(RESTARTS)).toBeNull();
  });

  /** Picks MOSS WARDEN again, on the map. */
  const comeBack = async () => {
    fireEvent.click(await waitFor(() => mark("MOSS WARDEN") ?? Promise.reject()));
    await waitFor(() => expect(pickedName()).toBe("MOSS WARDEN"));
    await part("On the map");
  };

  it("offers it again when you come back to them, while it is still true", async () => {
    const { runningRev } = await start();
    await saveSight("6");
    await waitFor(() => expect(offer()).toBeTruthy());
    fireEvent.click(mark("Person 3"));
    await waitFor(() => expect(pickedName()).toBe("Person 3"));
    await says("No changes");
    expect(offer()).toBeNull();
    fireEvent.click(rail("Records"));
    fireEvent.click(rail("Map"));
    await comeBack();
    await waitFor(() => expect(offer()).toBeTruthy());
    expect(sidebar().getByText("Saved as v1")).toBeTruthy();
    fireEvent.click(offer() as HTMLElement);
    await waitFor(() => expect(offer()).toBeNull());
    expect(runningRev()).toBe(1);
  });

  it("doesn't offer it when you come back after someone saved a later version", async () => {
    const { saveElsewhere } = await start();
    await saveSight("5");
    await waitFor(() => expect(offer()).toBeTruthy());
    fireEvent.click(mark("Person 3"));
    await saveElsewhere("rooms", "0", { light: u8(9) });
    await waitFor(() => expect(versionShown()).toBe("v2"));
    await comeBack();
    await says("No changes");
    expect(offer()).toBeNull();
  });

  it("offers nothing to load once the new version can't be played", async () => {
    const { runningRev } = await start(true, losing("playtest"));
    await saveSight("6");
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("No changes");
    // The old one still runs.
    expect(runningRev()).toBe(0);
    expect(offer()).toBeNull();
  });

  it("offers nothing to load while no game runs", async () => {
    await openMap(undefined, true, undefined, true);
    await pick();
    await saveSight("6");
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("No changes");
    expect(offer()).toBeNull();
  });
});

describe("Moving whoever is picked", () => {
  // Lower Stair rests at 2x in 400 by 300, so a square is 32 wide and the map starts at 8, 22.
  const on = (x: number, y: number) => ({ clientX: 24 + x * 32, clientY: 38 + y * 32 });
  const canvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
  const pointer = { pointerId: 1 };
  const press = (x: number, y: number) =>
    fireEvent.pointerDown(canvas(), { ...pointer, ...on(x, y) });
  const move = (x: number, y: number) =>
    fireEvent.pointerMove(canvas(), { ...pointer, buttons: 1, ...on(x, y) });
  const release = (x: number, y: number) => {
    fireEvent.pointerUp(canvas(), { ...pointer, ...on(x, y) });
    fireEvent.click(canvas(), on(x, y));
  };
  const boxes = () =>
    ["Across", "Down"].map(
      (name) => sidebar().getByRole<HTMLInputElement>("textbox", { name }).value,
    );
  const at = () => document.querySelector(".crt-map-picked p")?.textContent;
  const stands = () => mark("MOSS WARDEN").getAttribute("aria-label");
  const said = () => document.querySelector(".crt-map-picked .crt-sr-only")?.textContent;
  const arrow = (target: Element, key: string) => fireEvent.keyDown(target, { key: `Arrow${key}` });

  it("moves one square at a time and saves nothing until Save", async () => {
    const { calls, names } = await openMap();
    await pick();
    const previews = () => calls.filter(([name]) => name === "change_preview").length;
    const before = previews();
    press(2, 4);
    for (const [x, y] of [
      [3, 4],
      [4, 4],
      [4, 5],
    ] as const) {
      move(x, y);
      expect([boxes(), at()]).toEqual([[`${x}`, `${y}`], `${x} across, ${y} down`]);
    }
    await act(() => new Promise((done) => setTimeout(done, 150)));
    // Nobody is asked about the squares on the way.
    expect(previews()).toBe(before);
    release(4, 5);
    await says("2 changes, not saved");
    expect([boxes(), at(), stands()]).toEqual([
      ["4", "5"],
      "4 across, 5 down",
      "MOSS WARDEN, 4 across, 5 down",
    ]);
    await waitFor(() => expect(previews()).toBe(before + 1));
    expect(names()).toEqual([]);
  });

  it("saves the square they were dragged to, and keeps them there", async () => {
    const { names, sent } = await openMap();
    await pick();
    press(2, 4);
    move(4, 5);
    release(4, 5);
    await save();
    await waitFor(() => expect(names()).toEqual(["entity_propose", "changes_commit"]));
    expect(sent[0]?.[1]).toMatchObject({ ...PERSON, fields: { x: u8(4), y: u8(5) } });
    expect([boxes(), stands()]).toEqual([["4", "5"], "MOSS WARDEN, 4 across, 5 down"]);
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await says("No changes");
    expect([boxes(), stands()]).toEqual([["4", "5"], "MOSS WARDEN, 4 across, 5 down"]);
  });

  it("Escape cancels a drag and leaves your changes as they were", async () => {
    await openMap();
    await pick();
    await type("On the map", "Across", "3");
    await says("1 change, not saved");
    press(3, 4);
    move(6, 6);
    expect(boxes()).toEqual(["6", "6"]);
    fireEvent.keyDown(document.activeElement as Element, { key: "Escape" });
    fireEvent.keyDown(document.activeElement as Element, { key: "Escape", repeat: true });
    move(7, 6);
    release(7, 6);
    expect([boxes(), at(), pickedName()]).toEqual([["3", "4"], "3 across, 4 down", "MOSS WARDEN"]);
    expect([questions(), document.getElementById("ws-drawer")?.hidden]).toEqual([[], false]);
    await says("1 change, not saved");
  });

  it("cancels a drag when the pointer is lost", async () => {
    await openMap();
    await pick();
    press(2, 4);
    move(5, 5);
    fireEvent.pointerCancel(canvas(), pointer);
    expect([boxes(), stands()]).toEqual([["2", "4"], "MOSS WARDEN, 2 across, 4 down"]);
    await says("No changes");
  });

  it("moves the picked person with the arrow keys, and says where they are", async () => {
    const { names } = await openMap();
    await pick();
    // It is read with the name, once.
    const shown = () => document.querySelector(".crt-map-picked p");
    expect([at(), said()]).toEqual(["2 across, 4 down", ""]);
    expect(shown()?.closest("[aria-hidden=true]")).toBeNull();
    canvas().focus();
    arrow(canvas(), "Right");
    arrow(canvas(), "Right");
    arrow(canvas(), "Up");
    await act(() => new Promise((done) => setTimeout(done, 100)));
    expect([boxes(), said()]).toEqual([["4", "3"], ""]);
    // Each square is shown at once, but would be read out in the middle of a run.
    expect(shown()?.closest("[aria-hidden=true]")).toBeTruthy();
    // Only the last of a run is read.
    await waitFor(() => expect(said()).toBe("MOSS WARDEN, 4 across, 3 down, solid square"));
    const own = mark("MOSS WARDEN");
    own.focus();
    for (let i = 0; i < 4; i++) arrow(own, "Down");
    expect(document.activeElement).toBe(own);
    expect(boxes()).toEqual(["4", "7"]);
    expect(stands()).toBe("MOSS WARDEN, 4 across, 7 down");
    await waitFor(() => expect(said()).toContain("4 across, 7 down"));
    // The same key once more has nowhere to go.
    arrow(own, "Down");
    expect(boxes()).toEqual(["4", "7"]);
    await says("2 changes, not saved");
    expect(names()).toEqual([]);
  });

  it("keeps both places in view as the values change, on Now as on After", async () => {
    await openMap();
    await pick();
    const zoom = () => document.querySelector(".crt-map-zoom span")?.textContent?.split(" · ")[1];
    fireEvent.click(button("Follow change"));
    const near = zoom();
    await type("On the map", "Across", "11");
    const far = zoom();
    expect([near, far]).toEqual(["3x", "2x"]);
    fireEvent.click(await screen.findByRole("button", { name: "Now" }));
    expect([zoom(), button("Follow change").ariaPressed]).toEqual([far, "true"]);
    fireEvent.click(button("Discard"));
    expect(zoom()).toBe(near);
  });

  it("does nothing with arrows while a text box or list has focus", async () => {
    await openMap();
    await pick();
    const badge = await box("On the map", "Badge");
    const map = screen.getByRole("combobox", { name: "Map" });
    const back = screen.getByRole("button", { name: "‹ On this map" });
    // The list comes last, as Down opens it.
    for (const target of [badge, back, mark("Person 3"), map])
      for (const key of ["Left", "Right", "Up", "Down"]) {
        act(() => target.focus());
        arrow(target, key);
      }
    fireEvent.keyDown(map, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    expect([boxes(), stands()]).toEqual([["2", "4"], "MOSS WARDEN, 2 across, 4 down"]);
    await says("No changes");
  });

  it("leaves Up and Down to a number box, one step each, and the map follows", async () => {
    await openMap();
    await pick();
    const down = await box("On the map", "Down");
    act(() => down.focus());
    arrow(down, "Up");
    expect([boxes(), stands()]).toEqual([["2", "5"], "MOSS WARDEN, 2 across, 5 down"]);
    arrow(down, "Down");
    arrow(down, "Down");
    expect([boxes(), stands()]).toEqual([["2", "3"], "MOSS WARDEN, 2 across, 3 down"]);
    for (const key of ["Left", "Right"]) arrow(down, key);
    expect(boxes()).toEqual(["2", "3"]);
  });

  it("asks before dragging someone else when you have unsaved changes", async () => {
    await openMap();
    await pick();
    await type("On the map", "Sight", "6");
    await says("1 change, not saved");
    press(8, 3);
    move(9, 3);
    move(10, 3);
    expect(questions()).toHaveLength(1);
    release(10, 3);
    expect(pickedName()).toBe("MOSS WARDEN");
    fireEvent.click(screen.getByRole("button", { name: "Discard edits" }));
    await noQuestion();
    // They are picked now, but nobody moved.
    await waitFor(() => expect(pickedName()).toMatch(/^Keeper/));
    await waitFor(() => expect(boxes()).toEqual(["8", "3"]));
    await says("No changes");
  });

  it("picks someone and drags them in one go, before they are read", async () => {
    const gate = hold();
    await openMap(async (name, _params, usual) => {
      if (name === "change_preview") await gate.held;
      return usual();
    });
    press(2, 4);
    move(4, 4);
    expect([pickedName(), at()]).toEqual(["MOSS WARDEN", "4 across, 4 down"]);
    release(5, 4);
    expect(at()).toBe("5 across, 4 down");
    await gate.release();
    await says("1 change, not saved");
    expect([boxes(), stands()]).toEqual([["5", "4"], "MOSS WARDEN, 5 across, 4 down"]);
  });

  it.each(["gone", "unreadable"])(
    "forgets a drop once they are %s, also when they come back",
    async (how) => {
      const gate = hold();
      const { emit, saveElsewhere } = await openMap(async (name, params, usual) => {
        if (name === "change_preview" && params.rev === 0) await gate.held;
        const reply = (await usual()) as { look: { marks: { name: string }[] } };
        if (name !== "map_look" || params.rev !== 1) return reply;
        if (how === "unreadable") throw { code: "CODEC", message: "damaged" };
        const marks = reply.look.marks.filter((each) => each.name !== "MOSS WARDEN");
        return { ...reply, look: { ...reply.look, marks } };
      });
      fireEvent.click(button("Follow agent"));
      press(2, 4);
      move(4, 4);
      release(5, 4);
      expect(at()).toBe("5 across, 4 down");
      await saveElsewhere("rooms", "0", { light: u8(9) });
      await waitFor(() => expect(mark("MOSS WARDEN")).toBeNull());
      await saveElsewhere("rooms", "0", { light: u8(8) });
      await waitFor(() => expect(boxes()).toEqual(["2", "4"]));
      expect(stands()).toBe("MOSS WARDEN, 2 across, 4 down");
      await says("No changes");
      // Nor does it keep an agent away.
      act(() => (document.activeElement as HTMLElement).blur());
      fireEvent.pointerOver(screen.getByRole("main", { name: "Agent chat" }));
      act(() => emit("ui.navigate", { pane: "changes", entity_type: null, entity_id: null }));
      expect(screen.getByLabelText("Changes panel")).toBeTruthy();
    },
  );

  it.each(["waits to be read", "is still in the hand"])(
    "lets a new version cancel a drag that %s, though they are still there",
    async (when) => {
      const gate = hold();
      const { saveElsewhere } = await openMap(async (name, _params, usual) => {
        if (name === "change_preview") await gate.held;
        return usual();
      });
      press(2, 4);
      move(4, 4);
      if (when === "waits to be read") release(5, 4);
      await saveElsewhere("rooms", "0", { light: u8(9) });
      await waitFor(() => expect(versionShown()).toBe("v1"));
      expect([pickedName(), at()]).toEqual(["MOSS WARDEN", "2 across, 4 down"]);
      if (when === "is still in the hand") release(5, 4);
      await gate.release();
      await waitFor(() => expect(boxes()).toEqual(["2", "4"]));
      await says("No changes");
    },
  );

  it("forgets a drop on the old version while the new one is still being read", async () => {
    const [looks, previews] = [hold(), hold()];
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      if (name === "map_look" && params.rev === 1) await looks.held;
      if (name === "change_preview") await previews.held;
      return usual();
    });
    await saveElsewhere("rooms", "0", { light: u8(9) });
    press(2, 4);
    move(4, 4);
    release(5, 4);
    await looks.release();
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await previews.release();
    await waitFor(() => expect(boxes()).toEqual(["2", "4"]));
    await says("No changes");
  });

  it("keeps a drop through a refresh that brings no new version", async () => {
    const gate = hold();
    const { emit, calls } = await openMap(async (name, _params, usual) => {
      if (name === "change_preview") await gate.held;
      return usual();
    });
    press(2, 4);
    move(4, 4);
    release(5, 4);
    const reads = () => calls.filter(([name]) => name === "project_get").length;
    const before = reads();
    act(() => emit("revision.committed", { project_id: FAKE_PROJECT_ID, rev: 0, summary: "" }));
    await waitFor(() => expect(reads()).toBeGreaterThan(before));
    await gate.release();
    await waitFor(() => expect(boxes()).toEqual(["5", "4"]));
    await says("1 change, not saved");
  });

  it("counts no change for someone who moved back, and leaves nothing to ask about", async () => {
    await openMap();
    await pick();
    press(2, 4);
    move(4, 5);
    release(4, 5);
    await says("2 changes, not saved");
    press(4, 5);
    move(2, 4);
    release(2, 4);
    await says("No changes");
    fireEvent.click(mark("Person 3"));
    expect([questions(), pickedName()]).toEqual([[], "Person 3"]);
  });

  it.each(["7", "300", "-", ""])(
    "shows and saves the dragged place after a number was typed in the editor (%s)",
    async (typed) => {
      const { sent } = await openMap();
      await pick();
      const across = await box("On the map", "Across");
      act(() => across.focus());
      fireEvent.change(across, { target: { value: typed } });
      const from = typed === "7" ? 7 : 2;
      expect(stands()).toBe(`MOSS WARDEN, ${from} across, 4 down`);
      press(from, 4);
      move(from + 1, 5);
      expect(boxes()).toEqual([`${from + 1}`, "5"]);
      release(from + 1, 5);
      await says("2 changes, not saved");
      expect(boxes()).toEqual([`${from + 1}`, "5"]);
      await save();
      await waitFor(() => expect(sent).toHaveLength(2));
      expect(sent[0]?.[1]).toMatchObject({ fields: { x: u8(from + 1), y: u8(5) } });
    },
  );

  it("moves nobody while a save runs, and cancels a drag that it catches", async () => {
    const gate = hold();
    await openMap(async (name, _params, usual) => {
      if (name === "changes_commit") await gate.held;
      return usual();
    });
    await pick();
    canvas().focus();
    arrow(canvas(), "Right");
    await waitFor(() => expect([button("Save").disabled, isOff("Save")]).toEqual([false, false]));
    press(3, 4);
    move(5, 5);
    fireEvent.click(button("Save"));
    await waitFor(() => expect(boxes()).toEqual(["3", "4"]));
    move(6, 6);
    release(6, 6);
    press(3, 4);
    move(5, 5);
    release(5, 5);
    arrow(canvas(), "Down");
    expect([boxes(), stands()]).toEqual([["3", "4"], "MOSS WARDEN, 3 across, 4 down"]);
    await gate.release();
    await says("No changes");
    expect([boxes(), stands()]).toEqual([["3", "4"], "MOSS WARDEN, 3 across, 4 down"]);
  });

  it("cancels a drag when a newer version arrives, and shows where that has them", async () => {
    const gate = hold();
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      if (name === "change_preview" && params.rev === 1) await gate.held;
      return usual();
    });
    await pick();
    press(2, 4);
    move(5, 5);
    await saveElsewhere("people", "lower:1", { x: u8(9) });
    // Also while their record is still being read from it.
    await waitFor(() => expect(stands()).toBe("MOSS WARDEN, 9 across, 4 down"));
    release(6, 6);
    await gate.release();
    await waitFor(() => expect([boxes(), at()]).toEqual([["9", "4"], "9 across, 4 down"]));
    await says("No changes");
  });

  it("moves nobody in a game that can't be edited", async () => {
    await openMap(undefined, false);
    await pick();
    press(2, 4);
    move(5, 5);
    release(5, 5);
    canvas().focus();
    expect(arrow(canvas(), "Right")).toBe(true);
    expect([boxes(), stands()]).toEqual([["2", "4"], "MOSS WARDEN, 2 across, 4 down"]);
    // Nor do they get picked by a drag.
    press(8, 3);
    move(9, 3);
    release(9, 3);
    expect(pickedName()).toBe("MOSS WARDEN");
  });

  it("moves nobody whose place can't be read", async () => {
    await openMap(async (name, _params, usual) => {
      const reply = (await usual()) as { records: Record<string, unknown>[] };
      if (name !== "change_preview") return reply;
      const strip = (view: unknown) => {
        const { outcome, ...rest } = view as { outcome?: object };
        return { ...rest, outcome: outcome && { ...outcome, place: undefined } };
      };
      const records = reply.records.map((r) => ({
        ...r,
        before: strip(r.before),
        after: r.after && strip(r.after),
      }));
      return { ...reply, records };
    });
    await pick();
    press(2, 4);
    move(5, 5);
    release(5, 5);
    canvas().focus();
    arrow(canvas(), "Right");
    expect([boxes(), stands()]).toEqual([["2", "4"], "MOSS WARDEN, 2 across, 4 down"]);
    await says("No changes");
  });

  const side = (name: "Now" | "After") => sidebar().getByRole("button", { name });
  const sides = () =>
    ["Now", "After"].map((name) =>
      sidebar().queryByRole("button", { name })?.getAttribute("aria-pressed"),
    );
  const NONE = [undefined, undefined];
  const HOME = "MOSS WARDEN, 2 across, 4 down";

  it("walks between Now and After from the editor", async () => {
    await openMap();
    await pick();
    expect(sides()).toEqual(NONE);
    await type("On the map", "Across", "6");
    expect([sides(), stands()]).toEqual([["false", "true"], "MOSS WARDEN, 6 across, 4 down"]);
    side("Now").focus();
    fireEvent.click(side("Now"));
    // Only the map goes back. What you typed is still there to be saved.
    expect([sides(), stands(), at(), boxes()]).toEqual([
      ["true", "false"],
      HOME,
      "2 across, 4 down",
      ["6", "4"],
    ]);
    // One of the two is always shown.
    fireEvent.click(side("Now"));
    expect(sides()).toEqual(["true", "false"]);
    arrow(side("Now"), "Right");
    await waitFor(() => expect(document.activeElement).toBe(side("After")));
    expect(boxes()).toEqual(["6", "4"]);
    fireEvent.click(side("After"));
    expect(stands()).toBe("MOSS WARDEN, 6 across, 4 down");
    await says("1 change, not saved");
  });

  it("shows After as soon as you move or change them, and to whoever is picked next", async () => {
    await openMap();
    await pick();
    canvas().focus();
    arrow(canvas(), "Right");
    fireEvent.click(side("Now"));
    // The next square is counted from where they are seen.
    arrow(canvas(), "Down");
    expect([sides(), stands()]).toEqual([["false", "true"], "MOSS WARDEN, 2 across, 5 down"]);
    fireEvent.click(side("Now"));
    press(2, 4);
    move(3, 5);
    expect([sides(), boxes()]).toEqual([
      ["false", "true"],
      ["3", "5"],
    ]);
    fireEvent.keyDown(canvas(), { key: "Escape" });
    expect([sides(), stands(), boxes()]).toEqual([["true", "false"], HOME, ["2", "5"]]);
    release(3, 5);
    await type("On the map", "Sight", "5");
    expect([sides(), stands()]).toEqual([["false", "true"], "MOSS WARDEN, 2 across, 5 down"]);
    fireEvent.click(side("Now"));
    fireEvent.click(mark("Person 3"));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(boxes()).toEqual(["8", "3"]));
    arrow(canvas(), "Right");
    expect(sides()).toEqual(["false", "true"]);
  });

  it.each(["Discard", "Save"])("has only one side again after %s", async (how) => {
    await openMap();
    await pick();
    await type("On the map", "Across", "6");
    fireEvent.click(side("Now"));
    if (how === "Save") await save();
    else fireEvent.click(button("Discard"));
    await waitFor(() => expect(sides()).toEqual(NONE));
    await says("No changes");
    const x = how === "Save" ? 6 : 2;
    expect(stands()).toBe(`MOSS WARDEN, ${x} across, 4 down`);
  });

  it("goes by a new version for Now, and keeps the focus when that leaves no other side", async () => {
    const { saveElsewhere } = await openMap();
    await pick();
    await type("On the map", "Across", "6");
    side("Now").focus();
    fireEvent.click(side("Now"));
    await saveElsewhere("people", "lower:1", { y: u8(6) });
    await waitFor(() => expect(stands()).toBe("MOSS WARDEN, 2 across, 6 down"));
    await waitFor(() => expect(isOff("Save")).toBe(false));
    expect(sides()).toEqual(["true", "false"]);
    expect(document.activeElement).toBe(side("Now"));
    // Another change is left, and that is not one the map shows.
    await type("In battle", "Level", "20");
    side("Now").focus();
    await saveElsewhere("people", "lower:1", { x: u8(6) });
    await waitFor(() => expect(sides()).toEqual(NONE));
    expect(stands()).toBe("MOSS WARDEN, 6 across, 6 down");
    expect(document.activeElement).toBe(await says("1 change, not saved"));
  });

  it("offers no other side for a change the map doesn't show", async () => {
    await openMap();
    await pick();
    await type("In battle", "Level", "20");
    await says("1 change, not saved");
    await waitFor(() => expect(button("Save").disabled).toBe(false));
    expect(sides()).toEqual(NONE);
  });

  /** The ends of the picked line of sight, in squares, each time it is painted. */
  function watchSight(...widths: number[]) {
    let points: number[][] = [];
    let lines: string[] = [];
    const drawing = {
      clearRect: () => {
        lines = [];
      },
      beginPath: () => {
        points = [];
      },
      moveTo: (x: number, y: number) => points.push([x, y]),
      lineTo: (x: number, y: number) => points.push([x, y]),
      stroke() {
        const { lineWidth, strokeStyle } = this as { lineWidth?: number; strokeStyle?: string };
        // Everyone else's has a dark edge of that width.
        const isMine =
          widths.includes(lineWidth ?? 0) &&
          !strokeStyle?.startsWith("rgba") &&
          points.length === 4;
        const [x = 0, y = 0] = points[1] ?? [];
        if (isMine) lines.push(`${Math.floor((x - 8) / 32)}, ${Math.floor((y - 22) / 32)}`);
      },
    };
    const context = new Proxy(drawing as object, {
      get: (known, name) => Reflect.get(known, name) ?? (() => {}),
    });
    // A suggestion's small picture in the chat has everyone's sight too.
    const contextOf = function (this: HTMLCanvasElement) {
      return this.matches(".crt-map-canvas") ? context : null;
    };
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(contextOf as never);
    document.documentElement.dataset.motion = "reduced";
    return () => lines.at(-1);
  }

  it("moves the sight line with the person, and changes it with Sees", async () => {
    // It is wider while Sees is in hand.
    const sees = watchSight(3, 5);
    await openMap();
    await pick();
    await waitFor(() => expect(sees()).toBe("6, 4"));
    await type("On the map", "Sight", "2");
    await waitFor(() => expect(sees()).toBe("4, 4"));
    canvas().focus();
    arrow(canvas(), "Right");
    await waitFor(() => expect(sees()).toBe("5, 4"));
    fireEvent.click(side("Now"));
    await waitFor(() => expect(sees()).toBe("6, 4"));
    fireEvent.click(side("After"));
    await waitFor(() => expect(sees()).toBe("5, 4"));
    await type("On the map", "Sight", "9");
    // Up to the wall.
    await waitFor(() => expect(sees()).toBe("10, 4"));
    await type("On the map", "Sight", "0");
    await waitFor(() => expect(sees()).toBeUndefined());
    fireEvent.click(button("Discard"));
    await waitFor(() => expect(sees()).toBe("6, 4"));
    document.documentElement.removeAttribute("data-motion");
  });

  it("goes back to what Sees was as soon as it is discarded, also with a slow preview", async () => {
    const sees = watchSight(3, 5);
    let gate: ReturnType<typeof hold> | null = null;
    await openMap(async (name, _params, usual) => {
      if (name === "change_preview") await gate?.held;
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "2");
    await waitFor(() => expect(sees()).toBe("4, 4"));
    gate = hold();
    button("Discard").focus();
    fireEvent.click(button("Discard"));
    await waitFor(() => expect(sees()).toBe("6, 4"));
    await type("On the map", "Across", "3");
    // The answer to Sees is still the last one there is.
    await waitFor(() => expect(sees()).toBe("7, 4"));
    await gate.release();
    await waitFor(() => expect(isOff("Save")).toBe(false));
    expect(sees()).toBe("7, 4");
    document.documentElement.removeAttribute("data-motion");
  });

  /** Their picture on the map goes by a value of its own, Look, and nothing is read any more once `stop` ran. */
  function withLook() {
    let isStopped = false;
    const picture = (id: number) => ({ set: "coats", id, label: `Coat ${id}`, field: "look" });
    const answer: Answer = async (name, params, usual) => {
      if (name === "change_preview" && isStopped) throw { code: "INTERNAL", message: "no answer" };
      const asked = (params.edits ?? []) as { schema_id: string; fields: Params }[];
      const look = asked.find((edit) => edit.schema_id === "people")?.fields.look;
      if (name === "change_preview")
        params.edits = asked.map(({ fields: { look: _, ...fields }, ...edit }) => ({
          ...edit,
          fields,
        }));
      const reply = (await usual()) as Record<string, unknown>;
      if (name === "entity_schemas") {
        const schemas = reply.schemas as { id: string; fields: { name: string }[] }[];
        const add = (fields: { name: string }[]) => {
          const sight = fields.find((field) => field.name === "sight");
          return [...fields, { ...sight, name: "look", label: "Look" }];
        };
        const own = schemas.map((s) => (s.id === "people" ? { ...s, fields: add(s.fields) } : s));
        return { ...reply, schemas: own };
      }
      if (name === "map_look") {
        const { marks, ...rest } = reply.look as { marks: { record?: { id: string } }[] };
        const own = marks.map((m) =>
          m.record?.id === "lower:1" ? { ...m, picture: picture(1) } : m,
        );
        return { ...reply, look: { ...rest, marks: own } };
      }
      if (name !== "change_preview") return reply;
      const dress = (view: unknown, value: unknown) => {
        const { record, outcome, ...rest } = view as {
          record: { fields: object };
          outcome: { main: object };
        };
        const { value: id } = value as { value: number };
        return {
          ...rest,
          record: { ...record, fields: { ...record.fields, look: value } },
          outcome: { ...outcome, main: { ...outcome.main, picture: picture(id) } },
        };
      };
      const records = (reply.records as Record<string, unknown>[]).map((record) =>
        record.schema_id === "people"
          ? {
              ...record,
              edits: { ...(record.edits as object), ...(look ? { look } : {}) },
              before: dress(record.before, u8(1)),
              after: record.after && dress(record.after, look ?? u8(1)),
            }
          : record,
      );
      return { ...reply, records };
    };
    return {
      answer,
      stop: () => {
        isStopped = true;
      },
    };
  }

  it.each(["Look", "Sight"])(
    "keeps the other change on the map when %s is taken back",
    async (off) => {
      const sees = watchSight(3, 5);
      const { answer, stop } = withLook();
      await openMap(answer);
      await pick();
      await type("On the map", "Look", "3");
      await type("On the map", "Sight", "2");
      await waitFor(() => expect(sees()).toBe("4, 4"));
      await waitFor(() => expect(isOff("Save")).toBe(false));
      stop();
      await type("On the map", off, off === "Look" ? "1" : "4");
      await waitFor(() => expect(sees()).toBe(off === "Look" ? "4, 4" : "6, 4"));
      // They still look or see otherwise than before.
      await says("1 change, not saved");
      expect(sides()).toEqual(["false", "true"]);
      // On the way to another number, such as from 4 to 42, nothing else goes back either.
      await type("On the map", off, "7");
      expect(sides()).toEqual(["false", "true"]);
      document.documentElement.removeAttribute("data-motion");
    },
  );

  it("has them as a version made elsewhere does, before their record is read from it", async () => {
    const sees = watchSight(3);
    const gate = hold();
    const { saveElsewhere } = await openMap(async (name, params, usual) => {
      if (name === "change_preview" && params.rev === 1) await gate.held;
      return usual();
    });
    await pick();
    await waitFor(() => expect(sees()).toBe("6, 4"));
    await saveElsewhere("people", "lower:1", { sight: u8(2) });
    await waitFor(() => expect(versionShown()).toBe("v1"));
    await waitFor(() => expect(sees()).toBe("4, 4"));
    expect(sides()).toEqual(NONE);
    await gate.release();
    await waitFor(async () => expect((await box("On the map", "Sight")).value).toBe("2"));
    expect(sees()).toBe("4, 4");
    document.documentElement.removeAttribute("data-motion");
  });

  it.each(["slow", "failed"])("bends their way halfway, also with a %s preview", async (how) => {
    const seen: number[][] = [];
    let [offX, offY] = [0, 0];
    const drawing = {
      setTransform: () => {
        [offX, offY] = [0, 0];
      },
      translate: (x: number, y: number) => {
        [offX, offY] = [x, y];
      },
      fillRect(x: number, y: number, width: number) {
        // The ring of whoever is picked is 2 px larger than a square on each side.
        const isRing = (this as { globalAlpha?: number }).globalAlpha === 0.22 && width === 36;
        if (isRing) seen.push([(x + offX - 6) / 32, (y + offY - 20) / 32]);
      },
    };
    const context = new Proxy(drawing as object, {
      get: (known, name) => Reflect.get(known, name) ?? (() => {}),
    });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as unknown as null);
    let clock = 0;
    vi.stubGlobal("requestAnimationFrame", (draw: (now: number) => void) =>
      setTimeout(() => {
        clock += 1000 / 60;
        draw(clock);
      }, 4),
    );
    vi.stubGlobal("cancelAnimationFrame", clearTimeout);
    let isLate = false;
    await openMap(async (name, _params, usual) => {
      if (name !== "change_preview" || !isLate) return usual();
      if (how === "failed") throw { code: "INTERNAL", message: "no answer" };
      await new Promise((done) => setTimeout(done, 700));
      return usual();
    });
    await pick();
    await type("On the map", "Across", "9");
    const across = () => seen.at(-1)?.[0] ?? 0;
    await waitFor(() => expect(across()).toBe(9));
    isLate = true;
    seen.length = 0;
    fireEvent.click(side("Now"));
    await waitFor(() => expect(across()).toBeLessThan(8), { interval: 2 });
    await type("On the map", "Across", "3");
    await waitFor(() => expect(across()).toBe(3));
    await new Promise((done) => setTimeout(done, 800));
    const steps = seen.map(([x = 0], i) => Math.abs(x - (seen[i - 1]?.[0] ?? x)));
    expect(Math.max(...steps)).toBeLessThan(3);
    expect(across()).toBe(3);
  });

  const row = async (name: string) =>
    (await box("On the map", name)).closest<HTMLElement>(".crt-value-row");
  /** The values that stand out, by their labels. */
  const lit = () =>
    [...sidebar().getByRole("form").querySelectorAll(".crt-value-row[data-pointed]")].map(
      (each) => each.querySelector(".crt-value-label")?.textContent,
    );

  it("lights the sight line when Sees is pointed at or focused", async () => {
    const lights = watchSight(5);
    await openMap();
    await pick();
    const [sight, across] = [await row("Sight"), await row("Across")];
    if (!sight || !across) throw new Error("no rows");
    expect(lights()).toBeUndefined();
    fireEvent.pointerEnter(sight);
    await waitFor(() => expect(lights()).toBe("6, 4"));
    fireEvent.pointerLeave(sight);
    await waitFor(() => expect(lights()).toBeUndefined());
    (await box("On the map", "Sight")).focus();
    await waitFor(() => expect(lights()).toBe("6, 4"));
    // Pointing elsewhere leaves the light of the box you are in.
    fireEvent.pointerEnter(across);
    await waitFor(() => expect(lights()).toBe("6, 4"));
    (await box("In battle", "Level")).focus();
    await waitFor(() => expect(lights()).toBeUndefined());
    document.documentElement.removeAttribute("data-motion");
  });

  it("lights nothing of the battle, also where that has a value of the same name", async () => {
    await openMap(async (name, _params, usual) => {
      const reply = (await usual()) as { records: Record<string, never>[] };
      if (name !== "change_preview") return reply;
      const records = reply.records.map((record) => {
        const { before } = record as unknown as {
          before: { record: { fields: object }; outcome: { place?: object } };
        };
        const { place } = before.outcome;
        if (!place) return record;
        const fields = { ...before.record.fields, level: u8(4) };
        const outcome = { ...before.outcome, place: { ...place, reach_field: "level" } };
        const view = { ...before, record: { ...before.record, fields }, outcome };
        return { ...record, before: view, after: view };
      });
      return { ...reply, records };
    });
    await pick();
    await box("In battle", "Level");
    fireEvent.pointerMove(canvas(), on(2, 4));
    expect(lit()).toEqual(["Across", "Down"]);
  });

  it("offers no other side between a save and the version it makes", async () => {
    let gate: ReturnType<typeof hold> | null = null;
    await openMap(async (name, _params, usual) => {
      if (name === "project_get") await gate?.held;
      return usual();
    });
    await pick();
    await type("On the map", "Sight", "2");
    await waitFor(() => expect(sides()).toEqual(["false", "true"]));
    gate = hold();
    await save();
    await waitFor(() => expect(sides()).toEqual(NONE));
    await gate.release();
    await waitFor(() => expect(stands()).toBe("MOSS WARDEN, 2 across, 4 down"));
    expect(sides()).toEqual(NONE);
  });

  it("lets the light go out with the editor", async () => {
    const lights = watchSight(5);
    await openMap();
    await pick();
    (await box("On the map", "Sight")).focus();
    await waitFor(() => expect(lights()).toBe("6, 4"));
    fireEvent.click(sidebar().getByRole("button", { name: "‹ On this map" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "On the map" })).toBeNull());
    await pick();
    await box("On the map", "Sight");
    expect(lights()).toBeUndefined();
    document.documentElement.removeAttribute("data-motion");
  });

  it("lights the values when the person is pointed at", async () => {
    await openMap();
    await pick();
    await box("On the map", "Sight");
    expect(lit()).toEqual([]);
    fireEvent.pointerMove(canvas(), on(2, 4));
    // Everything the map shows of them, and nothing of their battle.
    expect(lit()).toEqual(["Across", "Down", "Sight"]);
    fireEvent.pointerMove(canvas(), on(5, 6));
    expect(lit()).toEqual([]);
    fireEvent.pointerMove(canvas(), on(2, 4));
    fireEvent.pointerLeave(canvas());
    expect(lit()).toEqual([]);
    mark("MOSS WARDEN").focus();
    await waitFor(() => expect(lit()).toEqual(["Across", "Down", "Sight"]));
    canvas().focus();
    await waitFor(() => expect(lit()).toEqual([]));
  });

  it("lets no agent take the map away from under a drag", async () => {
    const { emit } = await openMap();
    fireEvent.click(button("Follow agent"));
    await pick();
    press(2, 4);
    move(4, 4);
    act(() => emit("agent.focus", { entity_type: "enemies", entity_id: "2", summary: "" }));
    release(4, 4);
    expect(boxes()).toEqual(["4", "4"]);
  });

  it("blocks saving when live preview availability marks an edited field unavailable", async () => {
    await openMap(async (name, _params, usual) => {
      const reply = (await usual()) as {
        records?: {
          schema_id: string;
          before: Record<string, unknown>;
          after: { record?: { fields?: { x?: { value?: number } } } } | null;
        }[];
      };
      if (name === "change_preview" && reply.records) {
        return {
          ...reply,
          records: reply.records.map((rec) =>
            rec.schema_id === "people" && rec.after?.record?.fields?.x?.value === 3
              ? {
                  ...rec,
                  after: {
                    ...rec.after,
                    availability: {
                      sight: {
                        state: "not_stored",
                        reason: "Sight is worked out on this layout.",
                      },
                    },
                  },
                }
              : rec,
          ),
        };
      }
      return reply;
    });
    await pick();
    await type("On the map", "Sight", "2");
    await type("On the map", "Across", "3");
    await waitFor(() =>
      expect(screen.getByText("Sight is worked out on this layout.")).toBeTruthy(),
    );
    expect(button("Save").disabled).toBe(true);
  });

  it("flows EnableStorageAction and member add/reorder beside the map into entity_propose", async () => {
    const orderList = (...nums: number[]) => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const { sent } = await openMap(async (name, params, usual) => {
      const reply = (await usual()) as Record<string, unknown>;
      if (name === "entity_schemas") {
        const schemas = (reply.schemas as Record<string, unknown>[]).map((s) =>
          s.id === "enemies"
            ? {
                ...s,
                members: {
                  label: "Pack",
                  item_label: "Member",
                  min_count: 1,
                  max_count: 4,
                  count_field: "pack_size",
                  order_field: "pack_order",
                  new_slot_sentinel: 255,
                  groups: ["Basics", "Loadout"],
                  can_add: true,
                  can_remove: true,
                  can_reorder: true,
                },
                fields: [
                  ...(s.fields as Record<string, unknown>[]),
                  {
                    name: "has_gear",
                    label: "Has gear",
                    field_type: { kind: "bool" },
                    constraints: { min: null, max: null, readonly: false },
                    display: {
                      short_label: null,
                      group: null,
                      member: null,
                      names: null,
                      picture: null,
                      technical: true,
                    },
                  },
                  {
                    name: "pack_order",
                    label: "Pack order",
                    field_type: {
                      kind: "list",
                      item_type: { kind: "u8" },
                      item_constraints: { min: 0, max: 255, readonly: false },
                      min_len: 1,
                      max_len: 4,
                    },
                    constraints: { min: null, max: null, readonly: false },
                    display: {
                      short_label: null,
                      group: null,
                      member: null,
                      names: null,
                      picture: null,
                      technical: true,
                    },
                  },
                  {
                    name: "pack_0_gear",
                    label: "Member 1 gear",
                    field_type: { kind: "u8" },
                    constraints: { min: 0, max: 50, readonly: false },
                    display: {
                      short_label: "Gear",
                      group: "Pack",
                      member: 0,
                      member_group: "Loadout",
                      names: null,
                      picture: null,
                      technical: false,
                    },
                  },
                ],
              }
            : s,
        );
        return { ...reply, schemas };
      }
      if (name === "change_preview") {
        const edits =
          (params.edits as { schema_id: string; fields: Record<string, unknown> }[]) ?? [];
        const foeEdit = edits.find((e) => e.schema_id === "enemies")?.fields ?? {};
        const upgraded = (foeEdit.has_gear as { value?: boolean } | undefined)?.value === true;
        const records = (
          reply.records as {
            schema_id: string;
            before: { record: { fields: Record<string, unknown> } };
            after: { record: { fields: Record<string, unknown> } } | null;
          }[]
        ).map((rec) => {
          if (rec.schema_id !== "enemies") return rec;
          const extraBefore = {
            has_gear: { kind: "bool", value: false },
            pack_order: orderList(0, 1),
          };
          const avail = {
            pack_0_gear: {
              state: "can_be_stored",
              reason: "Layout lacks gear slot.",
              enable_action: {
                label: "Enable gear",
                impact: "Adds a gear slot to every member.",
                field: "has_gear",
                value: { kind: "bool", value: true },
              },
            },
          };
          return {
            ...rec,
            before: {
              ...rec.before,
              record: {
                ...rec.before.record,
                fields: { ...rec.before.record.fields, ...extraBefore },
              },
              availability: avail,
            },
            after: rec.after
              ? {
                  ...rec.after,
                  record: {
                    ...rec.after.record,
                    fields: {
                      ...rec.after.record.fields,
                      ...extraBefore,
                      ...foeEdit,
                      ...(upgraded ? { pack_0_gear: { kind: "u8", value: 0 } } : {}),
                    },
                  },
                  ...(upgraded ? {} : { availability: avail }),
                }
              : null,
          };
        });
        return { ...reply, records };
      }
      if (name === "entity_propose" || name === "entity_batch_propose") {
        return { id: "prop-map-1" };
      }
      if (name === "changes_commit") {
        return { rev: 2 };
      }
      return reply;
    });

    await pick();
    const battle = await part("In battle");
    // EnableStorageAction and Add member work inside the linked battle record beside the map.
    fireEvent.click(within(battle).getByRole("button", { name: "Enable gear" }));
    await waitFor(() =>
      expect(within(battle).getByRole<HTMLInputElement>("textbox", { name: "Gear" }).value).toBe(
        "0",
      ),
    );
    fireEvent.click(within(battle).getByRole("button", { name: /Add member/i }));
    await save();

    await waitFor(() => expect(sent.some(([cmd]) => cmd === "entity_propose")).toBe(true));
    const propose = sent.find(([cmd]) => cmd === "entity_propose")?.[1];
    expect(propose?.fields).toEqual({
      has_gear: { kind: "bool", value: true },
      pack_order: orderList(0, 1, 255),
    });
  });

  it("clears dependent can_be_stored edits and moved member edits in MapEditor", async () => {
    const orderList = (...nums: number[]) => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const { sent } = await openMap(async (name, params, usual) => {
      const reply = (await usual()) as Record<string, unknown>;
      if (name === "entity_schemas") {
        const schemas = (reply.schemas as Record<string, unknown>[]).map((s) =>
          s.id === "enemies"
            ? {
                ...s,
                members: {
                  label: "Pack",
                  item_label: "Member",
                  min_count: 1,
                  max_count: 4,
                  count_field: "pack_size",
                  order_field: "pack_order",
                  new_slot_sentinel: 255,
                  groups: ["Basics", "Loadout"],
                  can_add: true,
                  can_remove: true,
                  can_reorder: true,
                },
                fields: [
                  ...(s.fields as Record<string, unknown>[]),
                  {
                    name: "has_gear",
                    label: "Has gear",
                    field_type: { kind: "bool" },
                    constraints: { min: null, max: null, readonly: false },
                    display: {
                      short_label: null,
                      group: null,
                      member: null,
                      names: null,
                      picture: null,
                      technical: true,
                    },
                  },
                  {
                    name: "pack_order",
                    label: "Pack order",
                    field_type: {
                      kind: "list",
                      item_type: { kind: "u8" },
                      item_constraints: { min: 0, max: 255, readonly: false },
                      min_len: 1,
                      max_len: 4,
                    },
                    constraints: { min: null, max: null, readonly: false },
                    display: {
                      short_label: null,
                      group: null,
                      member: null,
                      names: null,
                      picture: null,
                      technical: true,
                    },
                  },
                  {
                    name: "pack_0_lvl",
                    label: "Member 1 level",
                    field_type: { kind: "u8" },
                    constraints: { min: 1, max: 100, readonly: false },
                    display: {
                      short_label: "Level",
                      group: "Pack",
                      member: 0,
                      member_group: "Basics",
                      names: null,
                      picture: null,
                      technical: false,
                    },
                  },
                  {
                    name: "pack_0_gear",
                    label: "Member 1 gear",
                    field_type: { kind: "u8" },
                    constraints: { min: 0, max: 50, readonly: false },
                    display: {
                      short_label: "Gear",
                      group: "Pack",
                      member: 0,
                      member_group: "Loadout",
                      names: null,
                      picture: null,
                      technical: false,
                    },
                  },
                  {
                    name: "pack_1_lvl",
                    label: "Member 2 level",
                    field_type: { kind: "u8" },
                    constraints: { min: 1, max: 100, readonly: false },
                    display: {
                      short_label: "Level",
                      group: "Pack",
                      member: 1,
                      member_group: "Basics",
                      names: null,
                      picture: null,
                      technical: false,
                    },
                  },
                ],
              }
            : s,
        );
        return { ...reply, schemas };
      }
      if (name === "change_preview") {
        const edits =
          (params.edits as { schema_id: string; fields: Record<string, unknown> }[]) ?? [];
        const foeEdit = edits.find((e) => e.schema_id === "enemies")?.fields ?? {};
        const upgraded = (foeEdit.has_gear as { value?: boolean } | undefined)?.value === true;
        const records = (
          reply.records as {
            schema_id: string;
            before: { record: { fields: Record<string, unknown> } };
            after: { record: { fields: Record<string, unknown> } } | null;
          }[]
        ).map((rec) => {
          if (rec.schema_id !== "enemies") return rec;
          const extraBefore = {
            has_gear: { kind: "bool", value: false },
            pack_order: orderList(0, 1),
            pack_0_lvl: { kind: "u8", value: 10 },
            pack_1_lvl: { kind: "u8", value: 15 },
          };
          const avail = {
            pack_0_gear: {
              state: "can_be_stored",
              reason: "Layout lacks gear slot.",
              enable_action: {
                label: "Enable gear",
                impact: "Adds a gear slot to every member.",
                field: "has_gear",
                value: { kind: "bool", value: true },
              },
            },
          };
          return {
            ...rec,
            before: {
              ...rec.before,
              record: {
                ...rec.before.record,
                fields: { ...rec.before.record.fields, ...extraBefore },
              },
              availability: avail,
            },
            after: rec.after
              ? {
                  ...rec.after,
                  record: {
                    ...rec.after.record,
                    fields: {
                      ...rec.after.record.fields,
                      ...extraBefore,
                      ...foeEdit,
                      ...(upgraded ? { pack_0_gear: { kind: "u8", value: 0 } } : {}),
                    },
                  },
                  ...(upgraded ? {} : { availability: avail }),
                }
              : null,
          };
        });
        return { ...reply, records };
      }
      if (name === "entity_propose" || name === "entity_batch_propose") {
        return { id: "prop-map-2" };
      }
      if (name === "changes_commit") {
        return { rev: 2 };
      }
      return reply;
    });

    await pick();
    const battle = await part("In battle");

    // 1. Enable gear, edit Gear to 7, then Undo Enable gear -> dependent edit clears with 0 changes left.
    fireEvent.click(within(battle).getByRole("button", { name: "Enable gear" }));
    const gear = await within(battle).findByRole<HTMLInputElement>("textbox", { name: "Gear" });
    fireEvent.change(gear, { target: { value: "7" } });
    fireEvent.click(within(battle).getByRole("button", { name: /Undo enabling gear/i }));
    await waitFor(() =>
      expect(within(battle).getByRole("button", { name: "Enable gear" })).toBeTruthy(),
    );
    expect(screen.getByText("No changes")).toBeTruthy();

    // 2. Edit slot 0 Level to 99 then reorder [1, 0] -> slot 0 edit clears and is NOT sent to entity_propose.
    const slot0Row = battle.querySelector<HTMLElement>('[data-field="pack_0_lvl"]');
    const lvl = within(slot0Row as HTMLElement).getByRole<HTMLInputElement>("textbox", {
      name: "Level",
    });
    fireEvent.change(lvl, { target: { value: "99" } });
    fireEvent.click(within(battle).getByRole("button", { name: /Move .*position 2\) up/i }));
    await save();

    await waitFor(() => expect(sent.some(([cmd]) => cmd === "entity_propose")).toBe(true));
    const propose = sent.find(([cmd]) => cmd === "entity_propose")?.[1];
    expect(propose?.fields).toEqual({ pack_order: orderList(1, 0) });
  });
});
