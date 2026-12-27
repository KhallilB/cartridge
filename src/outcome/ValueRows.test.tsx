// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor, FieldDisplay } from "../ipc/types";
import { ValueRows, type ValueRowsProps } from "./ValueRows";
import type { NameEntry } from "./model";
import { useHighlight } from "./useHighlight";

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

const KINDS: readonly NameEntry[] = [
  { value: 0, name: "Guard (0)" },
  { value: 1, name: "Beast" },
  { value: 2, name: "Guard (2)" },
];
const SPELLS: readonly NameEntry[] = Array.from({ length: 20 }, (_, value) => ({
  value,
  name: `Spell ${String.fromCharCode(65 + value)}`,
}));
const NAMES = new Map([
  ["kinds", KINDS],
  ["spells", SPELLS],
]);
const KIND = u8("kind", "Enemy kind", { short_label: "Kind", group: "Enemy", names: "kinds" });
const SPELL = u8("spell", "Spell", { names: "spells" });

type Overrides = Partial<Omit<ValueRowsProps, "schema" | "base">>;

function show(
  fields: readonly FieldDescriptor[],
  base: Readonly<Record<string, FieldValue>>,
  overrides: Overrides = {},
) {
  const schema: EntitySchema = { id: "enemies", label: "Enemies", fields };
  const onChange = vi.fn();
  function Harness() {
    const [values, setValues] = useState({ ...base, ...overrides.values });
    const highlight = useHighlight();
    return (
      <ValueRows
        limits={{}}
        names={NAMES}
        memberTitles={[]}
        notes={[]}
        errors={{}}
        source="you"
        locked={false}
        {...overrides}
        schema={schema}
        base={base}
        values={values}
        highlight={highlight}
        onChange={(field, value) => {
          onChange(field, value);
          setValues((prev) => ({ ...prev, [field]: value }));
        }}
      />
    );
  }
  render(<Harness />);
  return onChange;
}

const control = (name: string) => screen.getByRole("combobox", { name });
const details = () => screen.getByRole("button", { name: "Technical details" });

async function choose(name: string, option: string) {
  fireEvent.click(control(name));
  const item = await screen.findByRole("option", { name: option });
  fireEvent.pointerDown(item, { pointerType: "mouse" });
  fireEvent.mouseMove(item);
  fireEvent.click(item);
}

describe("ValueRows", () => {
  it("shows the name and keeps the number under Technical details", () => {
    const pointer: FieldDescriptor = {
      ...u8("home", "Home address", { technical: true }),
      field_type: { kind: "pointer" },
      constraints: { min: null, max: null, readonly: true },
    };
    show([KIND, pointer], { kind: num(1), home: { kind: "pointer", value: 0x08000010 } });

    expect(control("Kind").textContent).toBe("Beast");
    expect(details().getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Enemy kind")).toBeNull();

    fireEvent.click(details());
    const detail = (term: string) => screen.getByText(term).nextElementSibling?.textContent;
    expect(detail("Enemy kind")).toBe("1");
    expect(detail("Home address")).toBe("0x08000010");
  });

  it("uses the short label only under its group's heading", () => {
    const size = { short_label: "Size" };
    show(
      [
        u8("crew", "Crew size", { ...size, group: "Crew" }),
        u8("hold", "Hold size", size),
        u8("deck", "Deck size", size),
      ],
      { crew: num(3), hold: num(4), deck: num(5) },
      { limits: { deck: { min: 5, max: 5, reason: null } } },
    );
    expect(screen.getByRole("textbox", { name: "Size" })).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Hold size" })).toBeTruthy();
    expect(screen.getByText("Deck size 5")).toBeTruthy();
  });

  it("puts the old value back from inside the control", async () => {
    const onChange = show([KIND], { kind: num(1) });
    await choose("Kind", "Guard (0)");

    const back = screen.getByRole("button", { name: "Put kind back to Beast" });
    // A narrow pane cuts it short, and a native hint can't be reached by keyboard.
    expect(back.hasAttribute("title")).toBe(false);
    act(() => back.focus());
    expect(await screen.findByText("Put back to Beast")).toBeTruthy();
    fireEvent.click(back);

    expect(onChange).toHaveBeenLastCalledWith("kind", num(1));
    expect(control("Kind").textContent).toBe("Beast");
    expect(screen.queryByRole("button", { name: /^Put kind back/ })).toBeNull();
    // The pressed button is gone, so the value it changed takes the focus.
    expect(document.activeElement).toBe(control("Kind"));
  });

  it("tells apart two choices with the same name", async () => {
    const onChange = show([KIND], { kind: num(1) });
    await choose("Kind", "Guard (2)");
    expect(onChange).toHaveBeenLastCalledWith("kind", num(2));
    expect(control("Kind").textContent).toBe("Guard (2)");
  });

  it("shows an unknown number as it is", () => {
    const onChange = show([KIND, SPELL], { kind: num(9), spell: num(99) });
    expect(control("Kind").textContent).toBe("9, Unknown");
    expect((control("Spell") as HTMLInputElement).value).toBe("99, Unknown");

    fireEvent.focus(control("Spell"));
    fireEvent.blur(control("Spell"));
    expect(onChange).not.toHaveBeenCalled();
  });

  it("puts a limit with one choice in the group heading", () => {
    const size = u8("size", "Pack size", { group: "Pack" });
    show(
      [size, u8("level", "Level", { group: "Pack", member: 0 })],
      { size: num(1), level: num(8) },
      { limits: { size: { min: 1, max: 1, reason: "1 of 1, can't grow yet" } } },
    );
    const pack = screen.getByRole("group", { name: "Pack 1 of 1, can't grow yet" });
    expect(within(pack).getByRole("textbox", { name: "Level" })).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "Pack size" })).toBeNull();
  });

  it("searches lists longer than 15 and replaces the old text", async () => {
    const onChange = show([SPELL], { spell: num(1) });
    const input = control("Spell") as HTMLInputElement;
    expect(input.value).toBe("Spell B");

    input.focus();
    expect(input.value.slice(input.selectionStart ?? 0, input.selectionEnd ?? 0)).toBe("Spell B");

    const type = (value: string) =>
      fireEvent.input(input, { target: { value }, inputType: "insertText" });
    type("ll t");
    expect((await screen.findAllByRole("option")).map((o) => o.textContent)).toEqual(["✓Spell T"]);
    fireEvent.click(screen.getByRole("option"));
    expect(onChange).toHaveBeenLastCalledWith("spell", num(19));

    // An emptied search box is not a choice.
    type("");
    fireEvent.blur(input);
    await waitFor(() => expect(input.value).toBe("Spell T"));
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["an exact name that others contain", ["Den 1", "Den 10", "Den 11"], " den 1 ", [0]],
    ["the only match", ["Den 1", "Attic"], "att", [1]],
    ["nothing when two share the exact name", ["Den 1", "Den 1", "Den 10"], "den 1", []],
    ["nothing when several match and none exactly", ["Den 10", "Den 11"], "den 1", []],
  ])("picks %s on Enter", async (_what, first, typed, expected) => {
    const names = [...first, ...SPELLS.map(({ name }) => name)];
    const spells = names.map((name, value) => ({ value, name }));
    const onChange = show([SPELL], { spell: num(20) }, { names: new Map([["spells", spells]]) });
    const input = control("Spell") as HTMLInputElement;
    input.focus();
    fireEvent.input(input, { target: { value: typed }, inputType: "insertText" });
    await waitFor(() => expect(screen.getAllByRole("option").length).toBeLessThan(5));
    expect(input.getAttribute("aria-activedescendant")).toBeNull();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onChange.mock.calls).toEqual(expected.map((value) => ["spell", num(value)]));
  });

  it("selects the new name after a choice, so typing replaces it", async () => {
    show([SPELL], { spell: num(1) });
    const input = control("Spell") as HTMLInputElement;
    input.focus();
    for (const [typed, name] of [
      ["ll t", "Spell T"],
      ["ll c", "Spell C"],
    ] as const) {
      fireEvent.input(input, { target: { value: typed }, inputType: "insertText" });
      fireEvent.click(await screen.findByRole("option", { name }));
      expect(input.value).toBe(name);
      expect([input.selectionStart, input.selectionEnd]).toEqual([0, name.length]);
    }
  });

  it("stays marked while it has focus, wherever the pointer goes", () => {
    show([KIND], { kind: num(1) });
    const row = control("Kind").closest(".crt-value-row") as HTMLElement;
    const marked = () => row.hasAttribute("data-pointed");
    fireEvent.pointerEnter(row);
    act(() => control("Kind").focus());
    fireEvent.pointerLeave(row);
    expect(marked()).toBe(true);
    act(() => control("Kind").blur());
    expect(marked()).toBe(false);
  });

  it.each([
    ["Kind", /Guard \(2\)/],
    ["Spell", /Spell C/],
  ])(
    "opens %s's list outside the pane, which would scroll to it or hide it",
    async (name, text) => {
      show([KIND, SPELL], { kind: num(1), spell: num(1) });
      fireEvent.click(control(name));
      if (name === "Spell") fireEvent.click(screen.getByRole("button", { name: /Toggle Spell/ }));
      const option = await screen.findByRole("option", { name: text });
      expect(option.closest(".crt-values")).toBeNull();
    },
  );

  it("shows a row in full once Tab reaches it", () => {
    show([KIND], { kind: num(1) });
    const row = control("Kind").closest(".crt-value-row") as HTMLElement;
    const pane = row.parentElement?.parentElement as HTMLElement;
    pane.style.overflowY = "auto";
    Object.defineProperty(pane, "scrollHeight", { value: 1000 });
    pane.getBoundingClientRect = () => new DOMRect(0, 0, 300, 400);
    row.getBoundingClientRect = () => new DOMRect(0, 390, 300, 36);
    fireEvent.keyUp(control("Kind"), { key: "ArrowDown" });
    expect(pane.scrollTop).toBe(0);
    fireEvent.keyUp(control("Kind"), { key: "Tab" });
    expect(pane.scrollTop).toBe(34);
  });

  it("leaves Escape to the panel while its list is closed", () => {
    const onEscape = vi.fn();
    document.addEventListener("keydown", onEscape, { once: true });
    show([SPELL], { spell: num(1) });
    const input = control("Spell") as HTMLInputElement;
    input.focus();
    fireEvent.keyDown(input, { key: "Escape" });
    expect(input.value).toBe("Spell B");
    expect(onEscape).toHaveBeenCalledTimes(1);
    document.removeEventListener("keydown", onEscape);
  });

  it("only brings the name back when Escape follows a search", () => {
    const onEscape = vi.fn();
    document.addEventListener("keydown", onEscape);
    show([SPELL], { spell: num(1) });
    const input = control("Spell") as HTMLInputElement;
    input.focus();
    fireEvent.input(input, { target: { value: "" }, inputType: "deleteContentBackward" });
    if (input.getAttribute("aria-expanded") === "true") fireEvent.keyDown(input, { key: "Escape" });
    expect([input.value, input.getAttribute("aria-expanded")]).toEqual(["", "false"]);
    onEscape.mockClear();

    fireEvent.keyDown(input, { key: "Escape" });
    expect(input.value).toBe("Spell B");
    expect(onEscape).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onEscape).toHaveBeenCalledTimes(1);
    document.removeEventListener("keydown", onEscape);
  });

  it("gives several members their own heading", () => {
    const level = (member: number) =>
      u8(`level_${member}`, `Pack ${member + 1} level`, {
        short_label: "Level",
        group: "Pack",
        member,
      });
    const titles = { memberTitles: ["Moss Guard"] };
    show([level(0)], { level_0: num(3) }, titles);
    expect(screen.getByRole("group", { name: "Pack" })).toBeTruthy();
    expect(screen.queryByText("Moss Guard")).toBeNull();
    cleanup();

    show([level(0), level(1)], { level_0: num(3), level_1: num(4) }, titles);
    const levelIn = (group: string) =>
      within(screen.getByRole("group", { name: group })).getByRole<HTMLInputElement>("textbox", {
        name: "Level",
      }).value;
    expect(levelIn("Moss Guard")).toBe("3");
    expect(levelIn("Pack 2")).toBe("4");
  });

  it("renders CanBeStored and NotStored fields absent from values on matte stone, never clear glass", () => {
    const gear = u8("gear", "Gear", { short_label: "Gear", group: "Loadout" });
    const trait: FieldDescriptor = {
      ...u8("trait", "Innate trait", { short_label: "Trait", group: "Loadout" }),
      constraints: { min: null, max: null, readonly: true },
    };
    const onChange = show(
      [KIND, gear, trait],
      { kind: num(1) },
      {
        availability: {
          gear: {
            state: "can_be_stored",
            reason: "This layout does not store gear yet.",
            enable_action: {
              label: "Enable gear",
              impact: "Adds a gear slot to every member.",
              field: "has_gear",
              value: { kind: "bool", value: true },
            },
          },
          trait: {
            state: "not_stored",
            reason: "Always worked out from name and kind.",
          },
        },
      },
    );

    expect(screen.getByText("This layout does not store gear yet.")).toBeTruthy();
    expect(screen.getByText("Always worked out from name and kind.")).toBeTruthy();

    const gearRow = document.querySelector('[data-field="gear"]');
    const traitRow = document.querySelector('[data-field="trait"]');
    expect(gearRow?.getAttribute("data-availability")).toBe("can_be_stored");
    expect(traitRow?.getAttribute("data-availability")).toBe("not_stored");
    expect(gearRow?.getAttribute("data-state")).not.toBe("proposed");
    expect(traitRow?.getAttribute("data-state")).not.toBe("proposed");

    fireEvent.click(screen.getByRole("button", { name: "Enable gear" }));
    expect(onChange).toHaveBeenCalledWith("has_gear", { kind: "bool", value: true });
  });

  it("keeps edited BitsetField readable on matte stone with undo button below without overlap", () => {
    const certs: FieldDescriptor = {
      name: "certs",
      label: "Certifications",
      field_type: {
        kind: "bitset",
        bits: [
          { bit: 0, label: "Helm" },
          { bit: 1, label: "Engine" },
        ],
        min_selected: 1,
      },
      constraints: { min: null, max: null, readonly: false },
      display: { ...DISPLAY, group: "Skills" },
    };
    show([certs], { certs: { kind: "bitset", value: 0b01 } });
    fireEvent.click(screen.getByRole("switch", { name: "Engine" }));

    const row = document.querySelector('[data-field="certs"]');
    expect(row?.getAttribute("data-state")).toBe("committed");
    expect(row?.getAttribute("data-multiline")).toBe("true");
    const undo = screen.getByRole("button", { name: "Put certifications back to Helm" });
    expect(undo).toBeTruthy();
  });

  it("shows Pending and Undo when EnableStorageAction is staged, and hides button when null or read-only", () => {
    const hasGear: FieldDescriptor = {
      name: "has_gear",
      label: "Has gear",
      field_type: { kind: "bool" },
      constraints: { min: null, max: null, readonly: false },
      display: { ...DISPLAY, technical: true },
    };
    const gear = u8("gear", "Gear", { short_label: "Gear", group: "Loadout" });
    const badge = u8("badge", "Badge", { short_label: "Badge", group: "Loadout" });
    const availability = {
      gear: {
        state: "can_be_stored" as const,
        reason: "This layout does not store gear yet.",
        enable_action: {
          label: "Enable gear",
          impact: "Adds a gear slot to every member.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
      badge: {
        state: "can_be_stored" as const,
        reason: "Free space is full.",
        enable_action: null,
      },
    };
    const onChange = show(
      [KIND, hasGear, gear, badge],
      { kind: num(1), has_gear: { kind: "bool", value: false } },
      { availability },
    );

    // enable_action: null renders NO button, only the matte-stone reason.
    const badgeRow = document.querySelector('[data-field="badge"]') as HTMLElement;
    expect(within(badgeRow).getByText("Free space is full.")).toBeTruthy();
    expect(within(badgeRow).queryByRole("button")).toBeNull();

    // Clicking Enable gear stages has_gear=true, shows Pending + impact + Undo button.
    const gearRow = document.querySelector('[data-field="gear"]') as HTMLElement;
    expect(within(gearRow).getByText("Adds a gear slot to every member.")).toBeTruthy();
    fireEvent.click(within(gearRow).getByRole("button", { name: "Enable gear" }));
    expect(onChange).toHaveBeenLastCalledWith("has_gear", { kind: "bool", value: true });
    expect(gearRow.getAttribute("data-staged")).toBe("true");
    expect(within(gearRow).getByText("Pending")).toBeTruthy();

    // Clicking Undo reverts has_gear back to baseline false.
    fireEvent.click(within(gearRow).getByRole("button", { name: /Undo/i }));
    expect(onChange).toHaveBeenLastCalledWith("has_gear", { kind: "bool", value: false });
    expect(gearRow.hasAttribute("data-staged")).toBe(false);
    expect(within(gearRow).getByRole("button", { name: "Enable gear" })).toBeTruthy();

    // Read-only (locked without waiting, or saved) renders NO button even when enable_action exists.
    cleanup();
    show(
      [KIND, hasGear, gear],
      { kind: num(1), has_gear: { kind: "bool", value: false } },
      { availability: { gear: availability.gear }, locked: true },
    );
    const lockedRow = document.querySelector('[data-field="gear"]') as HTMLElement;
    expect(within(lockedRow).getByText("This layout does not store gear yet.")).toBeTruthy();
    expect(within(lockedRow).queryByRole("button")).toBeNull();
  });

  it("shows Undo for non-bool EnableStorageAction even when action.field is absent from base, tags agent source, and uses clean aria-label", () => {
    const modeField: FieldDescriptor = {
      name: "layout_mode",
      label: "Layout mode",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 3, readonly: false },
      display: { ...DISPLAY, technical: true },
    };
    const moves = u8("custom_moves", "Custom moves", { short_label: "Moves", group: "Loadout" });
    const gear = u8("gear", "Gear", { short_label: "Gear", group: "Loadout" });
    const availability = {
      custom_moves: {
        state: "can_be_stored" as const,
        reason: "Layout does not store custom moves.",
        enable_action: {
          label: "Store custom moves",
          impact: "Upgrades layout to mode 2.",
          field: "layout_mode",
          value: { kind: "u8" as const, value: 2 },
        },
      },
      gear: {
        state: "can_be_stored" as const,
        reason: "No gear slot.",
        enable_action: {
          label: "Enable gear",
          impact: "Adds gear slot.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
    };
    const hasGear: FieldDescriptor = {
      name: "has_gear",
      label: "Has gear",
      field_type: { kind: "bool" },
      constraints: { min: null, max: null, readonly: false },
      display: { ...DISPLAY, technical: true },
    };

    // Case 1: AvailabilityRow with non-bool EnableStorageAction missing from base, source="agent".
    show(
      [KIND, modeField, hasGear, moves, gear],
      { kind: num(1), has_gear: { kind: "bool", value: false } },
      {
        availability,
        source: "agent",
        values: {
          kind: num(1),
          has_gear: { kind: "bool", value: false },
          layout_mode: { kind: "u8", value: 2 },
        },
      },
    );
    const movesRow = document.querySelector('[data-field="custom_moves"]') as HTMLElement;
    expect(movesRow.getAttribute("data-staged")).toBe("true");
    const pendingBadge = within(movesRow).getByText("Pending");
    expect(pendingBadge.getAttribute("data-source")).toBe("agent");
    const undoMoves = within(movesRow).getByRole("button", { name: "Cancel custom moves" });
    expect(undoMoves).toBeTruthy();

    // Case 2: Resolved storage upgrade banner with non-bool action.field absent from base, source="agent".
    cleanup();
    show(
      [KIND, modeField, moves],
      { kind: num(1) },
      {
        beforeAvailability: { custom_moves: availability.custom_moves },
        availability: {},
        source: "agent",
        values: {
          kind: num(1),
          layout_mode: { kind: "u8", value: 2 },
          custom_moves: num(10),
        },
      },
    );
    const bannerPending = screen.getByText("Pending");
    expect(bannerPending.getAttribute("data-source")).toBe("agent");
    expect(screen.getByRole("button", { name: "Cancel custom moves" })).toBeTruthy();
  });
});
