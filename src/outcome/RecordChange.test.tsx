// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { EntitySchema, FieldDescriptor, FieldDisplay } from "../ipc/types";
import { stubMotion, stubPlaces } from "../testing/fakeMotion";
import { pictureClient, stubDrawing } from "../testing/fakePictures";
import { RecordChange, type RecordChangeProps } from "./RecordChange";
import { openControl } from "./ValueRow";
import type { NameEntry, Outcome, RecordView } from "./model";

afterEach(cleanup);

const DISPLAY: FieldDisplay = {
  short_label: null,
  group: null,
  member: null,
  names: null,
  picture: null,
  technical: false,
};
const u8 = (name: string, label: string, display: Partial<FieldDisplay> = {}): FieldDescriptor => ({
  name,
  label,
  field_type: { kind: "u8" },
  constraints: { min: 0, max: 255, readonly: false },
  display: { ...DISPLAY, ...display },
});
const num = (value: number): FieldValue => ({ kind: "u8", value });

const SCHEMA: EntitySchema = {
  id: "patrols",
  label: "Patrols",
  fields: [
    u8("rank", "Patrol rank", { short_label: "Rank", names: "ranks" }),
    u8("badge", "Badge", { names: "badges", picture: "badges" }),
    u8("mood", "Mood"),
    u8("level", "Beast 1 level", { short_label: "Level", group: "Beasts", member: 0 }),
    u8("secret", "Secret", { technical: true }),
  ],
};
const RANKS = ["Scout", "Guard", "Captain"];
const names = (list: readonly string[]): readonly NameEntry[] =>
  list.map((name, value) => ({ value, name }));
const NAMES = new Map([
  ["ranks", names(RANKS)],
  ["badges", names(["Feather", "Shield"])],
]);
const BASE = { rank: num(0), badge: num(0), mood: num(3), level: num(8), secret: num(4) };
type Values = Readonly<Record<string, FieldValue>>;
const BASE_VALUES: Values = BASE;

const outcomeOf = (fields: Values): Outcome => ({
  main: {
    picture: null,
    title: { text: `${RANKS[Number(fields.rank?.value)]?.toUpperCase()} MARA`, field: "rank" },
    details: [{ text: `Code ${fields.secret?.value}`, field: "secret" }],
  },
  members: [
    {
      picture: null,
      title: { text: "Moss Hound", field: null },
      details: [{ text: `Lv ${fields.level?.value}`, field: "level" }],
    },
  ],
});
const view = (fields: Values): RecordView => ({
  record: { schema_id: "patrols", id: "0", fields },
  names: {},
  limits: {},
  outcome: outcomeOf(fields),
});

type Overrides = Partial<Omit<RecordChangeProps, "preview">> &
  Partial<RecordChangeProps["preview"]>;

/** `after` is what the runtime last worked out; by default it follows the values at once. */
function show(overrides: Overrides = {}) {
  const onChange = vi.fn();
  function Harness(over: Overrides) {
    const [edited, setEdited] = useState<Values>({});
    const values = { ...BASE, ...over.values, ...edited };
    const {
      before = view(BASE),
      after = view(values),
      notes = [],
      error = null,
      edits = Object.fromEntries(
        Object.entries(values).filter(
          ([name, value]) => !fieldValuesEqual(BASE_VALUES[name], value),
        ),
      ),
      values: _,
      ...props
    } = over;
    return (
      <RecordChange
        schema={SCHEMA}
        failed={null}
        names={NAMES}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        {...props}
        preview={{ schema_id: "patrols", entity_id: "0", before, after, notes, error, edits }}
        values={values}
        onChange={(field, value) => {
          onChange(field, value);
          setEdited((prev) => ({ ...prev, [field]: value }));
        }}
      />
    );
  }
  const { rerender } = render(<Harness {...overrides} />);
  return { onChange, update: (next: Overrides) => rerender(<Harness {...next} />) };
}

const result = () => within(screen.getByRole("region", { name: "Result" }));
const side = (caption: string) => within(result().getByRole("figure", { name: caption }));
const isChanged = (text: string) =>
  side("After").getByText(text).closest("[data-changed]") !== null;
const part = (name: RegExp) => result().getByRole("button", { name });
const level = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
const row = (field: string) =>
  document.querySelector<HTMLElement>(`.crt-value-row[data-field="${field}"]`) as HTMLElement;

describe("RecordChange", () => {
  it("names a record and its members itself when the game leaves their titles blank", () => {
    const blank = (fields: Values): RecordView => {
      const seen = view(fields);
      const untitled = { text: " ", field: null };
      return {
        ...seen,
        record: { ...seen.record, label: "Tollgate" },
        outcome: {
          main: { picture: null, title: { text: "", field: "rank" }, details: [] },
          members: [{ picture: null, title: untitled, details: [] }],
        },
      };
    };
    show({ before: blank(BASE), after: blank(BASE) });
    expect(part(/^Tollgate, change patrol rank$/)).toBeTruthy();
    expect(result().getByText("Beasts 1")).toBeTruthy();
  });

  it("shows one picture until something changes, then Now and After", () => {
    show();
    expect(result().getAllByRole("figure")).toHaveLength(1);
    expect(result().getByText("Select anything to change it")).toBeTruthy();
    expect(result().getByText("SCOUT MARA")).toBeTruthy();

    fireEvent.change(level(), { target: { value: "9" } });
    expect(side("Now").getByText("Lv 8")).toBeTruthy();
    expect(isChanged("Lv 9")).toBe(true);
    expect(isChanged("SCOUT MARA")).toBe(false);
    expect(result().queryByText("Select anything to change it")).toBeNull();

    // A value the result doesn't show is still a change.
    fireEvent.click(screen.getByRole("button", { name: "Put level back to 8" }));
    expect(result().getAllByRole("figure")).toHaveLength(1);
    fireEvent.change(screen.getByRole("textbox", { name: "Mood" }), { target: { value: "5" } });
    expect(isChanged("Lv 8")).toBe(false);
  });

  it("opens a value from the part of the result it drives", async () => {
    show();
    fireEvent.click(part(/^SCOUT MARA/));
    expect(await screen.findByRole("option", { name: "Captain" })).toBeTruthy();
    cleanup();

    show();
    fireEvent.click(part(/^Lv 8/));
    await waitFor(() => expect(document.activeElement).toBe(level()));
    expect([level().selectionStart, level().selectionEnd]).toEqual([0, 1]);
    // Nothing drives this one, so there is nothing to open.
    expect(result().queryByRole("button", { name: /Moss Hound/ })).toBeNull();
  });

  it("opens Technical details first when the value is in there", async () => {
    show();
    expect(screen.queryByRole("textbox", { name: "Secret" })).toBeNull();
    fireEvent.click(part(/^Code 4/));
    const secret = screen.getByRole("textbox", { name: "Secret" });
    const panel = secret.closest<HTMLElement>(".kb-disclosure-panel");
    // At once, so its row can be scrolled to. Opening it by hand is animated again.
    expect(panel?.style.transition).toBe("none");
    await waitFor(() => expect(document.activeElement).toBe(secret));
    await waitFor(() => expect(panel?.style.transition).toBe(""));
  });

  it("highlights a value and its part from either side, by pointer and by focus", () => {
    show();
    const lit = () => [part(/^Lv 8/), row("level")].map((el) => el.hasAttribute("data-pointed"));
    expect(lit()).toEqual([false, false]);

    for (const side of [part(/^Lv 8/), row("level")]) {
      fireEvent.pointerEnter(side);
      expect(lit()).toEqual([true, true]);
      fireEvent.pointerLeave(side);
      expect(lit()).toEqual([false, false]);
    }
    for (const side of [part(/^Lv 8/), level()]) {
      act(() => side.focus());
      expect(lit()).toEqual([true, true]);
      act(() => side.blur());
      expect(lit()).toEqual([false, false]);
    }
  });

  it("keeps the last good After and says why beside the value", () => {
    const after = view({ ...BASE, level: num(9) });
    const error = "Beast 1 level: must be 1 to 100";
    const { update } = show({ values: { level: num(200) }, after, error });
    expect(side("After").getByText("Lv 9")).toBeTruthy();
    expect(side("After").getByText("not updated")).toBeTruthy();
    expect(within(row("level")).getByText("Must be 1 to 100")).toBeTruthy();
    expect(screen.queryByText(error)).toBeNull();

    // The reason names its value, so another change makes no difference.
    update({ values: { level: num(200), mood: num(9) }, after, error });
    expect(within(row("level")).getByText("Must be 1 to 100")).toBeTruthy();

    // Without a name it could be about either change, so it goes under the result.
    update({ values: { level: num(200), mood: num(9) }, after, error: "Too heavy" });
    expect(
      within(result().getByRole("figure", { name: "After" })).queryByText("Too heavy"),
    ).toBeNull();
    expect(screen.getByRole("alert").textContent).toBe("Too heavy");

    // With only one change since After, it must be about that one.
    update({ values: { level: num(9), mood: num(9) }, after, error: "Too heavy" });
    expect(within(row("mood")).getByText("Too heavy")).toBeTruthy();
  });

  it.each(["Beast 1 level: must be 1 to 100", "Too heavy"])(
    "drops the reason %j while its value is corrected, and never moves it",
    (error) => {
      const refused = { after: view(BASE), edits: { level: num(200) }, error };
      const shown = error === "Too heavy" ? error : "Must be 1 to 100";
      const { update } = show({ ...refused, values: { level: num(200) } });
      expect(within(row("level")).getByText(shown)).toBeTruthy();

      // Something else changes, so the reason still stands where it is.
      const mood = { mood: num(9) };
      update({ ...refused, values: { level: num(200), ...mood }, updating: true });
      expect(within(row("level")).getByText(shown)).toBeTruthy();
      expect(document.querySelectorAll(".crt-result-reason")).toHaveLength(0);

      update({ ...refused, values: { level: num(20), ...mood }, updating: true });
      expect(screen.queryByText(shown)).toBeNull();
      expect(screen.queryByText(error)).toBeNull();
    },
  );

  it("hides a removed member's values only while After is good", () => {
    const { level: _, ...rest } = BASE;
    const after = view(rest);
    const values = { mood: num(9) };
    const { update } = show({ after, values });
    expect(row("level")).toBeNull();
    update({ after, values, updating: true });
    expect(row("level")).toBeNull();
    update({ after, values, error: "Mood: must be 1 to 5" });
    expect(row("level")).toBeTruthy();
    update({ after, values, failed: "The game file can't be read" });
    expect(row("level")).toBeTruthy();
  });

  it("keeps a refused value's reason beside it after a member was removed", () => {
    const { level: _, ...rest } = BASE;
    const values = { mood: num(9) };
    show({ after: view(rest), values, edits: values, error: "Too heavy" });
    expect(within(row("mood")).getByText("Too heavy")).toBeTruthy();
    expect(document.querySelectorAll(".crt-result-reason")).toHaveLength(0);
  });

  it("doesn't pretend to show an After it doesn't have", () => {
    const { update } = show({ values: { level: num(9) }, after: null });
    expect(result().getAllByRole("figure")).toHaveLength(1);
    expect(result().getByText("Lv 8")).toBeTruthy();

    // An older refusal says nothing about values that couldn't be checked.
    const error = "Beast 1 level: must be 1 to 100";
    const failed = "The game file can't be read";
    update({ values: { level: num(9) }, after: null, error, failed });
    expect(screen.queryByText("Must be 1 to 100")).toBeNull();
    expect(side("After").getByText("Can't show this yet")).toBeTruthy();
    expect(side("After").queryByText(/Lv/)).toBeNull();
    // Inside After, whose height is fixed, so the rows below stay put.
    expect(side("After").getByRole("alert").textContent).toBe(failed);
    expect(screen.getAllByText(failed)).toHaveLength(1);
  });

  it("uses the picture a note offers", () => {
    const text = "Still the Feather badge.";
    const offer = { label: "Use Shield", value: num(1) };
    const { onChange } = show({
      values: { rank: num(1) },
      notes: [{ field: "badge", text, offer }],
    });
    fireEvent.click(within(row("badge")).getByRole("button", { name: "Use Shield" }));
    expect(onChange).toHaveBeenCalledWith("badge", num(1));
  });

  it("announces After once it settles", () => {
    vi.useFakeTimers();
    try {
      show();
      const live = () => result().getByRole("status").textContent;
      const type = (value: string) => fireEvent.change(level(), { target: { value } });
      const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));
      wait(1000);
      expect(live()).toBe("");
      type("1");
      wait(200);
      type("12");
      wait(200);
      expect(live()).toBe("");
      wait(1000);
      expect(live()).toBe("After: SCOUT MARA Code 4, Moss Hound Lv 12");
    } finally {
      vi.useRealTimers();
    }
  });

  it("announces nothing while After is out of date, refused or being worked out", () => {
    vi.useFakeTimers();
    try {
      const live = () => result().getByRole("status").textContent;
      const wait = () => act(() => vi.advanceTimersByTime(1000));
      const values = { level: num(9) };
      const { update } = show({ values, updating: true });
      wait();
      expect(live()).toBe("");
      update({ values });
      wait();
      expect(live()).toBe("After: SCOUT MARA Code 4, Moss Hound Lv 9");

      // Still true of the last answer, so nothing new is read out until the next one.
      const next = { values: { level: num(200) } };
      update({ ...next, after: view({ ...BASE, level: num(10) }), updating: true });
      wait();
      expect(live()).toBe("After: SCOUT MARA Code 4, Moss Hound Lv 9");
      update({ ...next, after: view({ ...BASE, level: num(9) }), error: "Too heavy" });
      wait();
      expect(live()).toBe("");
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps its caption and parts while a save or refresh finishes", async () => {
    show({ locked: true, waiting: true });
    expect(result().getByText("Select anything to change it")).toBeTruthy();
    expect(part(/^Lv 8/).getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(part(/^Lv 8/));
    await act(() => new Promise(requestAnimationFrame));
    expect(document.activeElement).toBe(document.body);
    cleanup();

    show({ locked: true });
    expect(side("Now").queryAllByRole("button")).toEqual([]);
  });

  it("keeps the focused value highlighted while the pointer is over another", () => {
    show();
    const lit = (field: string) => row(field).hasAttribute("data-pointed");
    act(() => level().focus());
    for (const other of [row("mood"), part(/^SCOUT MARA/)]) {
      fireEvent.pointerEnter(other);
      expect(lit("level")).toBe(true);
      fireEvent.pointerLeave(other);
      expect(lit("level")).toBe(true);
    }
    fireEvent.pointerEnter(row("mood"));
    expect(lit("mood")).toBe(true);
  });

  it("shows a saved change as Before and After, with nothing to press in it", () => {
    show({ values: { level: num(9) }, saved: true, locked: true });
    expect(side("Before").getByText("Lv 8")).toBeTruthy();
    expect(side("After").getByText("Lv 9")).toBeTruthy();
    expect(result().queryAllByRole("button")).toEqual([]);
  });

  it("marks the agent's change as suggested and lists only its values", () => {
    show({ values: { level: num(9) }, source: "agent", only: new Set(["level"]) });
    expect(row("level").dataset.state).toBe("proposed");
    expect(row("rank")).toBeNull();
    // Its value isn't listed, so the title opens nothing.
    expect(result().queryByRole("button", { name: /MARA/ })).toBeNull();
  });

  describe("with pictures", () => {
    beforeEach(() => void stubDrawing());
    afterEach(() => {
      vi.unstubAllGlobals();
      vi.restoreAllMocks();
    });

    const BADGES = ["Feather", "Shield"];
    const withPictures = (fields: Values): RecordView => {
      const { main, members } = outcomeOf(fields);
      const id = Number(fields.badge?.value);
      const badge = { set: "badges", id, label: BADGES[id] ?? "", field: "badge" };
      const hound = { set: "beasts", id: 7, label: "Moss Hound", field: null };
      const outcome = {
        main: { ...main, picture: badge },
        members: members.map((member) => ({ ...member, picture: hound })),
      };
      return { ...view(fields), outcome };
    };
    const showPictures = (badge: number, more: Overrides, widthOf = (_: number) => 64) => {
      const { client, pictures } = pictureClient(widthOf);
      const values = { badge: num(badge) };
      show({
        before: withPictures(BASE),
        after: withPictures({ ...BASE, ...values }),
        values,
        pictures: { client, projectId: "p1", rev: 4 },
        ...more,
      });
      return pictures;
    };
    const drawn = (figure: string) =>
      side(figure).queryAllByRole("img", { hidden: true }).length +
      document.querySelectorAll(`[aria-label="${figure}"] canvas[aria-hidden]`).length;

    it("describes the picture in words", async () => {
      showPictures(1, { saved: true, locked: true });
      expect(await side("Before").findByRole("img", { name: "Before: Feather" })).toBeTruthy();
      expect(side("After").getByRole("img", { name: "After: Shield" })).toBeTruthy();
      // A member's name is right beside its picture, so it isn't said twice.
      expect(side("After").queryByRole("img", { name: /Moss Hound/ })).toBeNull();
      cleanup();

      vi.useFakeTimers();
      try {
        showPictures(1, {});
        act(() => vi.advanceTimersByTime(1000));
        expect(result().getByRole("status").textContent).toBe(
          "After: SCOUT MARA Code 4, Shield picture, Moss Hound Lv 8",
        );
      } finally {
        vi.useRealTimers();
      }
    });

    it("leaves a picture that can't be read out of the words", async () => {
      vi.useFakeTimers();
      try {
        showPictures(1, {}, (id) => (id === 1 ? 0 : 64));
        await act(() => vi.advanceTimersByTimeAsync(50));
        act(() => vi.advanceTimersByTime(1000));
        expect(result().getByRole("status").textContent).toBe(
          "After: SCOUT MARA Code 4, Moss Hound Lv 8",
        );
      } finally {
        vi.useRealTimers();
      }
    });

    it("says that a picture's value is wrong", () => {
      showPictures(1, { errors: { badge: "Not one of these" } });
      const control = screen.getByRole("button", { name: "Badge: Shield" });
      expect(control.getAttribute("aria-invalid")).toBe("true");
      cleanup();
      showPictures(1, {});
      expect(
        screen.getByRole("button", { name: "Badge: Shield" }).getAttribute("aria-invalid"),
      ).toBeNull();
    });

    const settle = () => act(() => new Promise((done) => setTimeout(done, 50)));
    const lists = () => screen.queryAllByRole("listbox").length;
    const LOCKED = { locked: true, waiting: true };

    it("never opens the grid by itself once it unlocks", async () => {
      const props = { pictures: { ...pictureClient(() => 64), projectId: "p1", rev: 4 } };
      const { update } = show({ ...props, ...LOCKED });
      const press = () => act(() => openControl(row("badge")));
      press();
      await settle();
      expect(lists()).toBe(0);
      update(props);
      await settle();
      expect(lists()).toBe(0);

      // Locking closes one that is open, and it stays closed.
      press();
      await waitFor(() => expect(lists()).toBe(1));
      update({ ...props, ...LOCKED });
      await waitFor(() => expect(lists()).toBe(0));
      update(props);
      await settle();
      expect(lists()).toBe(0);
    });

    const LONG = Array.from({ length: 20 }, (_, i) => RANKS[i] ?? `Rank ${i}`);
    it.each([
      ["short", RANKS],
      ["long", LONG],
    ])("lets a %s list be looked at while locked, but not used", async (_, ranks) => {
      const props = { names: new Map([...NAMES, ["ranks", names(ranks)]]) };
      const { onChange, update } = show({ ...props, ...LOCKED });
      const press = () => act(() => openControl(row("rank")));
      press();
      await waitFor(() => expect(lists()).toBe(1));
      fireEvent.click(screen.getByRole("option", { name: "Guard" }));
      expect(onChange).not.toHaveBeenCalled();
      // Unlocking neither opens nor closes it.
      const before = lists();
      update(props);
      await settle();
      expect(lists()).toBe(before);
      fireEvent.keyDown(document.activeElement as Element, { key: "Escape" });
      await waitFor(() => expect(lists()).toBe(0));
      update({ ...props, ...LOCKED });
      update(props);
      await settle();
      expect(lists()).toBe(0);
    });

    it("opens the grid from the picture, and marks only a changed one", async () => {
      showPictures(0, { values: { mood: num(9) } });
      const picture = await side("After").findByRole("button", {
        name: "After: Feather, change badge",
      });
      expect(picture.hasAttribute("data-changed")).toBe(false);
      fireEvent.click(picture);
      const shield = await screen.findByRole("option", { name: "Shield" });
      fireEvent.click(shield);
      expect(row("badge").textContent).toContain("Shield");
      cleanup();

      showPictures(1, {});
      const changed = await side("After").findByRole("button", { name: /^After: Shield/ });
      expect(changed.hasAttribute("data-changed")).toBe(true);
    });

    it("shows the result without a picture that can't be read", async () => {
      const pictures = showPictures(1, {}, (id) => (id === 0 ? 64 : 0));
      // Their space is kept until the answer comes.
      expect([drawn("Now"), drawn("After")]).toEqual([2, 2]);
      await waitFor(() => expect([drawn("Now"), drawn("After")]).toEqual([1, 0]));
      expect(side("After").getByText("SCOUT MARA")).toBeTruthy();
      expect(side("After").getByText("Moss Hound")).toBeTruthy();
      expect(screen.queryByRole("alert")).toBeNull();
      // Both sides are read at the version the preview was made from, in one call for each set.
      expect(pictures.mock.calls.map(([{ rev, set, ids }]) => [rev, set, ids])).toEqual([
        [4, "badges", [0, 1]],
        [4, "beasts", [7]],
      ]);
    });
  });

  describe("while it moves", () => {
    let motion: ReturnType<typeof stubMotion>;
    beforeEach(() => {
      motion = stubMotion();
      whole = 400;
      // Now is the left half and After the right. On its own, a side is all of it.
      stubPlaces((el) => {
        if (el.matches(".crt-result")) return { width: whole };
        if (el.matches(".crt-record-change")) return { height: rowTop(null) };
        if (!el.matches("figure")) return el.matches(".crt-value-row") ? { top: rowTop(el) } : {};
        const sides = [...(el.parentElement?.children ?? [])].filter((one) =>
          one.matches("figure:not([inert])"),
        );
        const width = whole / sides.length;
        return { left: sides.indexOf(el) * width, width };
      });
    });
    let whole = 400;
    const rowTop = (el: Element | null) => {
      const rows = [...document.querySelectorAll(".crt-value-row")];
      return (el ? rows.indexOf(el) : rows.length) * 30;
    };
    afterEach(() => {
      motion.restore();
      vi.unstubAllGlobals();
      vi.restoreAllMocks();
    });

    const figure = (name: string) => result().getByRole("figure", { name });
    const startOf = (el: Element) =>
      Number.parseFloat(String(motion.running(el)[0]?.frames[0]?.translate));
    const change = (value: string) => fireEvent.change(level(), { target: { value } });
    const undo = () => fireEvent.click(screen.getByRole("button", { name: "Put level back to 8" }));

    it("slides After out from where Now was, and keeps focus on the part that had it", () => {
      show();
      const before = part(/^Lv 8/);
      act(() => before.focus());
      const alone = figure("Select anything to change it");
      change("9");
      expect(figure("After")).toBe(alone);
      expect([startOf(figure("Now")), startOf(figure("After"))]).toEqual([100, -100]);
      expect(document.activeElement).toBe(before);
    });

    it("shows only the latest value when it changes again before it settles", () => {
      show();
      for (const value of ["9", "10", "11"]) change(value);
      const shown = [...part(/^Lv 11, change/).querySelectorAll(".crt-swap > :not([inert])")];
      expect(shown.map((el) => el.textContent)).toEqual(["Lv 11"]);
    });

    it("turns round when the change is put back midway, and Now can't be used as it leaves", async () => {
      show();
      change("9");
      const now = figure("Now");
      const after = figure("After");
      for (const one of motion.running(after)) one.currentTime = 80;
      undo();
      expect(result().getAllByRole("figure")).toEqual([after]);
      expect(motion.running(after)).toHaveLength(1);
      // It had not reached its place, so it has less than the whole way to go back.
      expect(startOf(after)).toBeGreaterThan(0);
      expect(startOf(after)).toBeLessThan(100);
      expect(now.inert).toBe(true);
      expect(document.activeElement).toBe(level());

      // Changed again on the way back: one Now, and nothing left over.
      change("10");
      expect(document.querySelectorAll("figure")).toHaveLength(2);
      await act(async () => {
        for (const one of motion.running()) one.finish();
      });
      expect(result().getAllByRole("figure")).toHaveLength(2);
    });

    it("moves After into Now's place once it is saved, and not before", async () => {
      const at = (rev: number) => ({ client: undefined, projectId: "p1", rev });
      const { update } = show({ values: { level: num(9) }, pictures: at(4) });
      const after = figure("After");
      update({ values: { level: num(9) }, pictures: at(4), locked: true, waiting: true });
      expect(motion.running(after)).toEqual([]);
      const before = view({ ...BASE, level: num(9) });
      update({ before, after: null, values: { level: num(9) }, pictures: at(5), savedAt: 5 });
      expect(figure("Select anything to change it")).toBe(after);
      expect(startOf(after)).toBe(100);
      // The colour crosses first.
      expect(motion.running(after)[0]?.delay).toBeGreaterThan(0);
      expect(isLevelShown("Lv 9")).toBe(true);
      await act(async () => {
        for (const one of motion.running()) one.finish();
      });
      expect(document.querySelectorAll("figure")).toHaveLength(1);
    });

    it("only goes back when another version drops the change", () => {
      const at = (rev: number) => ({ client: undefined, projectId: "p1", rev });
      const { update } = show({ values: { level: num(9) }, pictures: at(4), savedAt: 4 });
      const [now, after] = [figure("Now"), figure("After")];
      update({ after: null, pictures: at(5), savedAt: 4 });
      expect(motion.running(after)[0]?.delay).toBe(0);
      expect(startOf(now)).toBe(-100);
      expect(document.querySelector("[data-fresh]")).toBeNull();
    });

    it("draws Now as wide as it would be here when it leaves after a resize", () => {
      show();
      change("9");
      const now = figure("Now");
      whole = 800;
      undo();
      expect([now.style.left, now.style.width]).toEqual(["200px", "400px"]);
    });

    it("moves no rows when Technical details closes", async () => {
      show();
      const toggle = screen.getByRole("button", { name: "Technical details" });
      fireEvent.click(toggle);
      expect(await screen.findByRole("textbox", { name: "Secret" })).toBeTruthy();
      act(motion.layout);
      fireEvent.click(toggle);
      await waitFor(() => expect(row("secret")).toBeNull());
      act(motion.layout);
      expect(motion.running()).toEqual([]);
    });
    const isLevelShown = (text: string) => result().queryByText(text) !== null;

    it("goes straight to the end with reduced motion", () => {
      const [addEventListener, removeEventListener] = [() => {}, () => {}];
      vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener, removeEventListener }));
      show();
      change("9");
      undo();
      expect(motion.running()).toEqual([]);
      expect(document.querySelectorAll("figure")).toHaveLength(1);
      expect(document.querySelector("[inert]")).toBeNull();
    });
  });

  it("keeps the height it has now when a change brings more details", () => {
    const more = view({ ...BASE, level: num(9) });
    const main = { ...outcomeOf(BASE).main };
    const details = [
      ...main.details,
      { text: "Swift", field: null },
      { text: "Tall", field: null },
    ];
    const after = { ...more, outcome: { main: { ...main, details }, members: [] } };
    show({ values: { level: num(9) }, after });
    const change = document.querySelector<HTMLElement>(".crt-record-change");
    expect(change?.dataset.details).toBe("1");
    expect(side("After").getByText("Tall")).toBeTruthy();
  });

  it("draws only the rows when the record has no outcome", () => {
    show({ before: { ...view(BASE), outcome: null } });
    expect(screen.queryByRole("region", { name: "Result" })).toBeNull();
    expect(level().value).toBe("8");
  });
});
