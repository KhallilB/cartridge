// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor, FieldDisplay } from "../ipc/types";
import { RecordChange, type RecordChangeProps } from "./RecordChange";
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
    u8("badge", "Badge", { names: "badges" }),
    u8("mood", "Mood"),
    u8("level", "Beast 1 level", { short_label: "Level", member: 0 }),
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
        preview={{ schema_id: "patrols", entity_id: "0", before, after, notes, error }}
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
const part = (name: RegExp) => result().getByRole("button", { name });
const level = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
const row = (field: string) =>
  document.querySelector<HTMLElement>(`.crt-value-row[data-field="${field}"]`) as HTMLElement;

describe("RecordChange", () => {
  it("shows one picture until something changes, then Now and After", () => {
    show();
    expect(result().getAllByRole("figure")).toHaveLength(1);
    expect(result().getByText("Select anything to change it")).toBeTruthy();
    expect(result().getByText("SCOUT MARA")).toBeTruthy();

    fireEvent.change(level(), { target: { value: "9" } });
    expect(side("Now").getByText("Lv 8")).toBeTruthy();
    expect(side("After").getByText("Lv 9").hasAttribute("data-same")).toBe(false);
    expect(side("After").getByText("SCOUT MARA").hasAttribute("data-same")).toBe(true);
    expect(result().queryByText("Select anything to change it")).toBeNull();

    // A value the result doesn't show is still a change.
    fireEvent.click(screen.getByRole("button", { name: "Put level back to 8" }));
    expect(result().getAllByRole("figure")).toHaveLength(1);
    fireEvent.change(screen.getByRole("textbox", { name: "Mood" }), { target: { value: "5" } });
    expect(side("After").getByText("Lv 8").hasAttribute("data-same")).toBe(true);
  });

  it("opens a value from the part of the result it drives", async () => {
    show();
    fireEvent.click(part(/^SCOUT MARA/));
    expect(await screen.findByRole("option", { name: "Captain" })).toBeTruthy();
    cleanup();

    show();
    fireEvent.click(part(/^Lv 8/));
    expect(document.activeElement).toBe(level());
    expect([level().selectionStart, level().selectionEnd]).toEqual([0, 1]);
    // Nothing drives this one, so there is nothing to open.
    expect(result().queryByRole("button", { name: /Moss Hound/ })).toBeNull();
  });

  it("opens Technical details first when the value is in there", async () => {
    show();
    expect(screen.queryByRole("textbox", { name: "Secret" })).toBeNull();
    fireEvent.click(part(/^Code 4/));
    const secret = await screen.findByRole("textbox", { name: "Secret" });
    await waitFor(() => expect(document.activeElement).toBe(secret));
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

    // With two changes since then, it could be either, so neither is blamed.
    update({ values: { level: num(200), mood: num(9) }, after, error });
    expect(within(row("level")).queryByText(/1 to 100/)).toBeNull();
    expect(screen.getByRole("alert").textContent).toBe(error);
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
    expect(screen.getByText("The game file can't be read")).toBeTruthy();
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

  it("draws only the rows when the record has no outcome", () => {
    show({ before: { ...view(BASE), outcome: null } });
    expect(screen.queryByRole("region", { name: "Result" })).toBeNull();
    expect(level().value).toBe("8");
  });
});
