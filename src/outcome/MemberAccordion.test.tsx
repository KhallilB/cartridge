// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor, FieldDisplay } from "../ipc/types";
import { RecordChange } from "./RecordChange";
import { ValueRows } from "./ValueRows";
import type { OutcomePiece, PreviewRecord } from "./model";
import outcomeCss from "./outcome.css?raw";
import { useHighlight } from "./useHighlight";

afterEach(cleanup);

const DISPLAY: FieldDisplay = {
  short_label: null,
  group: "Crew",
  member: null,
  names: null,
  picture: null,
  technical: false,
};

function memberField(
  slot: number,
  suffix: string,
  shortLabel: string,
  memberGroup: string,
  fieldType: FieldDescriptor["field_type"] = { kind: "u8" },
): FieldDescriptor {
  return {
    name: `crew_${slot}_${suffix}`,
    label: `Member ${slot + 1} ${shortLabel.toLowerCase()}`,
    field_type: fieldType,
    constraints: { min: 0, max: 100, readonly: false },
    display: { ...DISPLAY, short_label: shortLabel, member: slot, member_group: memberGroup },
  };
}

const RICH_SCHEMA: EntitySchema = {
  id: "squads",
  label: "Squads",
  members: {
    label: "Crew",
    item_label: "Member",
    min_count: 1,
    max_count: 4,
    groups: ["Basics", "Strength", "Loadout"],
  },
  fields: [
    // Intentionally out of group order to prove profile `members.groups` ordering wins.
    memberField(0, "gear", "Gear", "Loadout"),
    memberField(0, "lvl", "Level", "Basics"),
    memberField(0, "strength", "Strength", "Strength", {
      kind: "scaled_int",
      storage: "u16",
      raw_max: 255,
      display_max: 31,
    }),
    memberField(1, "gear", "Gear", "Loadout"),
    memberField(1, "lvl", "Level", "Basics"),
    memberField(1, "strength", "Strength", "Strength", {
      kind: "scaled_int",
      storage: "u16",
      raw_max: 255,
      display_max: 31,
    }),
  ],
};

const RICH_BASE: Readonly<Record<string, FieldValue>> = {
  crew_0_lvl: { kind: "u8", value: 12 },
  crew_0_strength: { kind: "scaled_int", value: { display: 15, raw: 124 } },
  crew_1_lvl: { kind: "u8", value: 18 },
  crew_1_strength: { kind: "scaled_int", value: { display: 20, raw: 165 } },
  crew_1_gear: { kind: "u8", value: 3 },
};

const MEMBER_PIECES: readonly OutcomePiece[] = [
  {
    picture: null,
    title: { text: "Helmsman", field: null, label: null },
    details: [{ text: "Lv 12", field: "crew_0_lvl", label: null }],
    summary: "Scaled strength · Gear available",
  },
  {
    picture: null,
    title: { text: "Navigator", field: null, label: null },
    details: [{ text: "Lv 18", field: "crew_1_lvl", label: null }],
    summary: "Custom gear",
  },
];

describe("MemberAccordion", () => {
  it("keeps one member open at a time with 1-line closed rows and profile-ordered groups", () => {
    function Harness() {
      const [values, setValues] = useState(RICH_BASE);
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={RICH_SCHEMA}
          base={RICH_BASE}
          values={values}
          limits={{}}
          availability={{
            crew_0_gear: {
              state: "can_be_stored",
              reason: "This layout does not store gear yet.",
            },
          }}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={MEMBER_PIECES}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={(field, value) => setValues((prev) => ({ ...prev, [field]: value }))}
        />
      );
    }

    render(<Harness />);

    const first = screen.getByRole("button", { name: /1\. Helmsman/ });
    const second = screen.getByRole("button", { name: /2\. Navigator/ });

    // Closed row shows primary detail and short summary on one line.
    expect(second.textContent).toContain("Lv 18");
    expect(second.textContent).toContain("Custom gear");

    // One member open at a time with aria-expanded and aria-controls.
    expect(first.getAttribute("aria-expanded")).toBe("true");
    expect(second.getAttribute("aria-expanded")).toBe("false");
    const firstPanelId = first.getAttribute("aria-controls");
    expect(firstPanelId).toBeTruthy();
    const firstPanel = document.getElementById(firstPanelId ?? "");
    expect(firstPanel?.hidden).toBe(false);

    // Sub-groups inside open member follow profile `members.groups` order: Basics, Strength, Loadout.
    const headings = within(firstPanel as HTMLElement)
      .getAllByRole("heading", { level: 5 })
      .map((h) => h.textContent);
    expect(headings).toEqual(["Basics", "Strength", "Loadout"]);
    expect(screen.getByText("This layout does not store gear yet.")).toBeTruthy();

    // Clicking the second member opens it and closes the first.
    fireEvent.click(second);
    expect(first.getAttribute("aria-expanded")).toBe("false");
    expect(second.getAttribute("aria-expanded")).toBe("true");
    expect(firstPanel?.hidden).toBe(true);
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Gear" }).value).toBe("3");

    // Clicking the open member collapses it cleanly.
    fireEvent.click(second);
    expect(second.getAttribute("aria-expanded")).toBe("false");
  });

  it("stays flat and simple when members have only 1-2 fields", () => {
    const simpleSchema: EntitySchema = {
      id: "patrols",
      label: "Patrols",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
      },
      fields: [
        memberField(0, "role", "Role", "Basics"),
        memberField(0, "lvl", "Level", "Basics"),
        memberField(1, "role", "Role", "Basics"),
        memberField(1, "lvl", "Level", "Basics"),
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      crew_0_role: { kind: "u8", value: 1 },
      crew_0_lvl: { kind: "u8", value: 10 },
      crew_1_role: { kind: "u8", value: 2 },
      crew_1_lvl: { kind: "u8", value: 12 },
    };
    function Harness() {
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={simpleSchema}
          base={base}
          values={base}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Scout", "2. Guard"]}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
        />
      );
    }

    render(<Harness />);
    // Flat rendering has no accordion triggers; both members' inputs are immediately visible.
    expect(screen.queryByRole("button", { name: /1\. Scout/ })).toBeNull();
    expect(screen.getAllByRole("textbox", { name: "Level" })).toHaveLength(2);
  });

  it("works inside RecordChange for Records and suggestion cards at 390 px", () => {
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: RICH_BASE },
        names: {},
        limits: {},
        availability: {
          crew_0_gear: { state: "can_be_stored", reason: "No gear slot in this layout." },
        },
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      after: null,
      notes: [],
      error: null,
      edits: {},
    };

    const edited = {
      ...RICH_BASE,
      crew_1_lvl: { kind: "u8", value: 22 } as const,
    };

    render(
      <div style={{ width: "390px" }}>
        <RecordChange
          schema={RICH_SCHEMA}
          preview={preview}
          failed={null}
          values={edited}
          names={new Map()}
          errors={{}}
          source="agent"
          locked={false}
          saved={false}
          onChange={vi.fn()}
        />
      </div>,
    );

    const second = screen.getByRole("button", { name: /2\. Navigator/ });
    expect(second.textContent).toContain("Suggested");
    // Keyboard activation via click/Enter/Space works on native button trigger.
    second.focus();
    expect(document.activeElement).toBe(second);
    fireEvent.click(second);
    expect(second.getAttribute("aria-expanded")).toBe("true");
  });

  it("treats omitted after.availability as empty instead of falling back to stale before", () => {
    const schema: EntitySchema = {
      id: "squads",
      label: "Squads",
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: "Loadout", member: null },
        },
        {
          name: "gear",
          label: "Squad gear",
          field_type: { kind: "u8" },
          constraints: { min: 0, max: 100, readonly: false },
          display: { ...DISPLAY, short_label: "Gear", group: null, member: 0 },
        },
      ],
    };
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: { has_gear: { kind: "bool", value: false } },
        },
        names: {},
        limits: {},
        availability: {
          gear: { state: "can_be_stored", reason: "Layout lacks gear slot." },
        },
        outcome: null,
      },
      // Rust omits empty availability via skip_serializing_if once layout upgrades.
      after: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: {
            has_gear: { kind: "bool", value: true },
            gear: { kind: "u8", value: 0 },
          },
        },
        names: {},
        limits: {},
        outcome: null,
      },
      notes: [],
      error: null,
      edits: { has_gear: { kind: "bool", value: true } },
    };

    render(
      <RecordChange
        schema={schema}
        preview={preview}
        failed={null}
        values={{
          has_gear: { kind: "bool", value: true },
          gear: { kind: "u8", value: 0 },
        }}
        names={new Map()}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        onChange={vi.fn()}
      />,
    );

    // Once after omits availability, gear is editable (not stale AvailabilityRow) and uses short_label.
    expect(screen.queryByText("Layout lacks gear slot.")).toBeNull();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Gear" }).value).toBe("0");
  });

  it("right-aligns trailing mark and chevron in a tail container even when summary is absent", () => {
    const piecesWithoutSummary: readonly OutcomePiece[] = MEMBER_PIECES.map((piece) => ({
      ...piece,
      summary: null,
    }));
    function Harness() {
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={RICH_SCHEMA}
          base={RICH_BASE}
          values={RICH_BASE}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={piecesWithoutSummary}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
        />
      );
    }
    render(<Harness />);
    const second = screen.getByRole("button", { name: /2\. Navigator/ });
    expect(second.querySelector(".crt-member-tail .crt-member-chevron")).toBeTruthy();
  });

  it("shows a danger-outlined error mark on collapsed members with validation errors", () => {
    function Harness() {
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={RICH_SCHEMA}
          base={RICH_BASE}
          values={RICH_BASE}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={MEMBER_PIECES}
          notes={[]}
          errors={{ crew_1_lvl: "Must be 1 to 100" }}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
        />
      );
    }

    render(<Harness />);
    // Member 2 starts collapsed, yet its row surfaces data-invalid and an Error mark.
    const secondTrigger = screen.getByRole("button", { name: /2\. Navigator/ });
    expect(secondTrigger.getAttribute("aria-expanded")).toBe("false");
    expect(secondTrigger.closest(".crt-member-item")?.hasAttribute("data-invalid")).toBe(true);
    expect(within(secondTrigger).getByText(/Error/)).toBeTruthy();
  });

  it("adds members via new_slot_sentinel, announces politely, and disables with plain reason at max or full free space", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const mutableSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        min_count: 1,
        max_count: 3,
        count_field: "crew_size",
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 3,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    const onChange = vi.fn();

    function Harness({
      limits = {},
    }: {
      readonly limits?: Readonly<
        Record<string, { min: number | null; max: number | null; reason: string | null }>
      >;
    }) {
      const [values, setValues] = useState(base);
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={mutableSchema}
          base={base}
          values={values}
          limits={limits}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={MEMBER_PIECES}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={(field, value) => {
            onChange(field, value);
            setValues((prev) => ({ ...prev, [field]: value }));
          }}
        />
      );
    }

    render(<Harness />);
    const addBtn = screen.getByRole<HTMLButtonElement>("button", { name: /Add member/i });
    expect(addBtn.disabled).toBe(false);
    expect(addBtn.hasAttribute("title")).toBe(false);

    // Clicking Add appends sentinel 255 to order_field and announces politely.
    fireEvent.click(addBtn);
    expect(onChange).toHaveBeenLastCalledWith("crew_order", orderList(0, 1, 255));
    const live = document.querySelector('[aria-live="polite"]');
    expect(live?.textContent).toMatch(/Added member/i);

    // At max_count = 3, Add is disabled with plain reason and no native title hint.
    expect(addBtn.disabled).toBe(true);
    expect(addBtn.hasAttribute("title")).toBe(false);
    expect(screen.getByText("Maximum reached")).toBeTruthy();

    // Dynamic limits[count_field].max (full free space) caps growth at 2 with its plain reason.
    cleanup();
    render(<Harness limits={{ crew_size: { min: 1, max: 2, reason: "Free space is full" } }} />);
    const cappedAdd = screen.getByRole<HTMLButtonElement>("button", { name: /Add member/i });
    expect(cappedAdd.disabled).toBe(true);
    expect(screen.getByText("Free space is full")).toBeTruthy();
  });

  it("removes middle member, restores focus, announces politely, and disables remove at min_count", async () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const threeSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        min_count: 1,
        max_count: 4,
        order_field: "crew_order",
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        ...RICH_SCHEMA.fields,
        memberField(2, "lvl", "Level", "Basics"),
        memberField(2, "strength", "Strength", "Strength"),
        memberField(2, "gear", "Gear", "Loadout"),
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_2_lvl: { kind: "u8", value: 22 },
      crew_2_strength: { kind: "u8", value: 14 },
      crew_2_gear: { kind: "u8", value: 1 },
      crew_order: orderList(0, 1, 2),
    };
    const onChange = vi.fn();
    function Harness() {
      const [values, setValues] = useState(base);
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={threeSchema}
          base={base}
          values={values}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator", "3. Engineer"]}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={(field, value) => {
            onChange(field, value);
            setValues((prev) => ({ ...prev, [field]: value }));
          }}
        />
      );
    }

    render(<Harness />);
    // Remove middle member (index 1 -> Navigator).
    const removeSecond = screen.getByRole<HTMLButtonElement>("button", {
      name: /Remove .*Navigator/i,
    });
    expect(removeSecond.hasAttribute("title")).toBe(false);
    fireEvent.click(removeSecond);
    expect(onChange).toHaveBeenLastCalledWith("crew_order", orderList(0, 2));

    // Announces removal and restores focus to adjacent member trigger (now 2. Engineer).
    const live = document.querySelector('[aria-live="polite"]');
    expect(live?.textContent).toMatch(/Removed/i);
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole("button", { name: /2\. Engineer/ }));
    });

    // Remove second remaining member -> at min_count = 1, last Remove button is disabled.
    fireEvent.click(screen.getByRole("button", { name: /Remove .*Engineer/i }));
    expect(onChange).toHaveBeenLastCalledWith("crew_order", orderList(0));
    const remainingRemove = screen.getByRole<HTMLButtonElement>("button", {
      name: /Remove .*Helmsman/i,
    });
    expect(remainingRemove.disabled).toBe(true);
  });

  it("reorders members via Move up/down buttons and Alt+ArrowUp/Down with polite announcements and focus retention", async () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const reorderSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        order_field: "crew_order",
        can_add: false,
        can_remove: false,
        can_reorder: true,
      },
    };
    const base: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    const onChange = vi.fn();
    function Harness() {
      const [values, setValues] = useState(base);
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={reorderSchema}
          base={base}
          values={values}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={MEMBER_PIECES}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={(field, value) => {
            onChange(field, value);
            setValues((prev) => ({ ...prev, [field]: value }));
          }}
        />
      );
    }

    render(<Harness />);
    // Move up on position 2 (Navigator) swaps [0, 1] -> [1, 0], with ActionTooltip and no title.
    const moveUp = screen.getByRole<HTMLButtonElement>("button", {
      name: /Move .*Navigator.* up/i,
    });
    expect(moveUp.hasAttribute("title")).toBe(false);
    act(() => moveUp.focus());
    expect(await screen.findByText("Move up")).toBeTruthy();
    fireEvent.click(moveUp);
    expect(onChange).toHaveBeenLastCalledWith("crew_order", orderList(1, 0));

    const live = document.querySelector('[aria-live="polite"]');
    expect(live?.textContent).toMatch(/position 1/i);
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole("button", { name: /1\. Navigator/ }));
    });

    // Alt+ArrowDown on 1. Navigator moves it back to position 2 ([0, 1]) and keeps focus on it.
    const navTrigger = screen.getByRole("button", { name: /1\. Navigator/ });
    fireEvent.keyDown(navTrigger, { key: "ArrowDown", altKey: true });
    expect(onChange).toHaveBeenLastCalledWith("crew_order", orderList(0, 1));
    expect(live?.textContent).toMatch(/position 2/i);
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole("button", { name: /2\. Navigator/ }));
    });
  });

  it("renders EnableStorageAction inside an expanded member, supports Undo, and omits buttons when null or read-only", () => {
    const schema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        order_field: "crew_order",
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      has_gear: { kind: "bool", value: false },
      crew_order: {
        kind: "list",
        value: [
          { kind: "u8", value: 0 },
          { kind: "u8", value: 1 },
        ],
      },
    };
    const onChange = vi.fn();

    function Harness({
      locked = false,
      withAction = true,
    }: { locked?: boolean; withAction?: boolean }) {
      const [values, setValues] = useState(base);
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={schema}
          base={base}
          values={values}
          limits={{}}
          availability={{
            crew_0_gear: {
              state: "can_be_stored",
              reason: "This layout does not store gear yet.",
              enable_action: withAction
                ? {
                    label: "Enable gear",
                    impact: "Adds a gear slot to every member.",
                    field: "has_gear",
                    value: { kind: "bool", value: true },
                  }
                : null,
            },
          }}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={MEMBER_PIECES}
          notes={[]}
          errors={{}}
          source={locked ? "agent" : "you"}
          locked={locked}
          highlight={highlight}
          onChange={(field, value) => {
            onChange(field, value);
            setValues((prev) => ({ ...prev, [field]: value }));
          }}
        />
      );
    }

    render(<Harness />);
    expect(screen.getByText("Adds a gear slot to every member.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Enable gear" }));
    expect(onChange).toHaveBeenLastCalledWith("has_gear", { kind: "bool", value: true });
    expect(screen.getByText("Pending")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Undo/i }));
    expect(onChange).toHaveBeenLastCalledWith("has_gear", { kind: "bool", value: false });

    // enable_action: null renders NO button.
    cleanup();
    render(<Harness withAction={false} />);
    expect(screen.getByText("This layout does not store gear yet.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Enable gear" })).toBeNull();

    // Read-only suggestion (locked without waiting) renders NO mutation or EnableStorageAction buttons.
    cleanup();
    render(<Harness locked={true} withAction={true} />);
    expect(screen.queryByRole("button", { name: "Enable gear" })).toBeNull();
    expect(screen.queryByRole("button", { name: /Add member/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Remove/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Move .* up/i })).toBeNull();
  });

  it("enables MemberAccordion controls on 1-2 field members when member mutation is declared", () => {
    const simpleMutableSchema: EntitySchema = {
      id: "patrols",
      label: "Patrols",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        order_field: "crew_order",
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        memberField(0, "role", "Role", "Basics"),
        memberField(0, "lvl", "Level", "Basics"),
        memberField(1, "role", "Role", "Basics"),
        memberField(1, "lvl", "Level", "Basics"),
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      crew_0_role: { kind: "u8", value: 1 },
      crew_0_lvl: { kind: "u8", value: 10 },
      crew_1_role: { kind: "u8", value: 2 },
      crew_1_lvl: { kind: "u8", value: 12 },
      crew_order: {
        kind: "list",
        value: [
          { kind: "u8", value: 0 },
          { kind: "u8", value: 1 },
        ],
      },
    };
    function Harness() {
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={simpleMutableSchema}
          base={base}
          values={base}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Scout", "2. Guard"]}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
        />
      );
    }

    render(<Harness />);
    expect(screen.getByRole("button", { name: /1\. Scout/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Add member/i })).toBeTruthy();
  });

  it("renders read-only suggestion cards without mutation or EnableStorageAction buttons at 390 px", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const mutableSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        order_field: "crew_order",
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const baseFields: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      has_gear: { kind: "bool", value: false },
      crew_order: orderList(0, 1),
    };
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: baseFields },
        names: {},
        limits: {},
        availability: {
          crew_0_gear: {
            state: "can_be_stored",
            reason: "This layout does not store gear yet.",
            enable_action: {
              label: "Enable gear",
              impact: "Adds a gear slot to every member.",
              field: "has_gear",
              value: { kind: "bool", value: true },
            },
          },
        },
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      after: null,
      notes: [],
      error: null,
      edits: { crew_order: orderList(1, 0) },
    };

    render(
      <div style={{ width: "390px" }}>
        <RecordChange
          schema={mutableSchema}
          preview={preview}
          failed={null}
          values={{ ...baseFields, crew_order: orderList(1, 0) }}
          names={new Map()}
          errors={{}}
          source="agent"
          locked={true}
          saved={false}
          onChange={vi.fn()}
        />
      </div>,
    );

    // Reordered titles render on matte stone, while mutation and upgrade buttons stay absent.
    expect(screen.getByRole("button", { name: /1\. Navigator/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /2\. Helmsman/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Add member/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Remove/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Move .* up/i })).toBeNull();
    expect(screen.queryByRole("button", { name: "Enable gear" })).toBeNull();
    // Agent suggestion pending member items tag data-source="agent" (never project lead color).
    const pendingItems = document.querySelectorAll('.crt-member-item[data-pending="true"]');
    expect(pendingItems.length).toBe(2);
    for (const item of pendingItems) {
      expect(item.getAttribute("data-source")).toBe("agent");
    }
  });

  it("ignores stale after.outcome member order while preview is updating for a new reorder", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const reorderSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        order_field: "crew_order",
        can_add: false,
        can_remove: false,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const baseFields: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: baseFields },
        names: {},
        limits: {},
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      // Stale after from an earlier edit (still in [0, 1] order) while user reordered to [1, 0].
      after: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: { ...baseFields, crew_0_lvl: { kind: "u8", value: 15 } },
        },
        names: {},
        limits: {},
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      notes: [],
      error: null,
      edits: { crew_0_lvl: { kind: "u8", value: 15 } },
    };

    render(
      <RecordChange
        schema={reorderSchema}
        preview={preview}
        failed={null}
        updating={true}
        values={{
          ...baseFields,
          crew_0_lvl: { kind: "u8", value: 15 },
          crew_order: orderList(1, 0),
        }}
        names={new Map()}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        onChange={vi.fn()}
      />,
    );

    const triggers = screen
      .getAllByRole("button")
      .filter((btn) => btn.classList.contains("crt-member-trigger"));
    expect(triggers[0]?.textContent).toContain("1. Navigator");
    expect(triggers[1]?.textContent).toContain("2. Helmsman");
  });

  it("ignores stale after when preview.error is non-null even if edits.order_field matches", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const reorderSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        order_field: "crew_order",
        can_add: false,
        can_remove: false,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const baseFields: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    // Stale after still has [0, 1] order while preview.edits already has [1, 0] and error !== null.
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: baseFields },
        names: {},
        limits: {},
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      after: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: { ...baseFields, crew_0_lvl: { kind: "u8", value: 15 } },
        },
        names: {},
        limits: {},
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      notes: [],
      error: "Not enough free space left in this game file",
      edits: { crew_order: orderList(1, 0) },
    };

    render(
      <RecordChange
        schema={reorderSchema}
        preview={preview}
        failed={null}
        values={{ ...baseFields, crew_order: orderList(1, 0) }}
        names={new Map()}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        onChange={vi.fn()}
      />,
    );

    const triggers = screen
      .getAllByRole("button")
      .filter((btn) => btn.classList.contains("crt-member-trigger"));
    expect(triggers[0]?.textContent).toContain("1. Navigator");
    expect(triggers[1]?.textContent).toContain("2. Helmsman");
    // Moved member must not expose editable inputs from stale after.
    expect(screen.queryByRole("textbox", { name: "Level" })).toBeNull();
  });

  it("uses min_count wording and keyboard-accessible reason when Remove is disabled at min_count", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const minSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        min_count: 1,
        max_count: 4,
        count_field: "crew_size",
        order_field: "crew_order",
        can_add: false,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_size",
          label: "Crew size",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 4, readonly: false },
          display: { ...DISPLAY, group: "Crew", short_label: "Size", technical: false },
        },
        ...RICH_SCHEMA.fields.filter((f) => f.display?.member === 0),
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      crew_size: { kind: "u8", value: 1 },
      crew_order: orderList(0),
      crew_0_lvl: { kind: "u8", value: 12 },
      crew_0_strength: { kind: "scaled_int", value: { display: 15, raw: 124 } },
    };
    function Harness() {
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={minSchema}
          base={base}
          values={base}
          limits={{
            crew_size: { min: 1, max: 1, reason: "Not enough free space left in this game file" },
          }}
          names={new Map()}
          memberTitles={["1. Helmsman"]}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
        />
      );
    }

    render(<Harness />);
    const removeBtn = screen.getByRole<HTMLButtonElement>("button", {
      name: /Remove Helmsman \(position 1\)/i,
    });
    expect(removeBtn.disabled).toBe(true);
    const describedId = removeBtn.getAttribute("aria-describedby");
    expect(describedId).toBeTruthy();
    const desc = document.getElementById(describedId ?? "");
    expect(desc?.textContent).toBe("Needs at least 1 member");
    expect(desc?.textContent).not.toContain("free space");
  });

  it("gives unique aria-labels to Move and Remove buttons when members share the same name", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const reorderSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        order_field: "crew_order",
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
    };
    const base: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    function Harness() {
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={reorderSchema}
          base={base}
          values={base}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Scout", "2. Scout"]}
          notes={[]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
        />
      );
    }
    render(<Harness />);
    expect(screen.getByRole("button", { name: "Move Scout (position 1) up" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Move Scout (position 2) up" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Move Scout (position 1) down" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Move Scout (position 2) down" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remove Scout (position 1)" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remove Scout (position 2)" })).toBeTruthy();
  });

  it("syncs displayed size_field count when order_field is dirty and shows order_field notes visibly", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const sizeSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        min_count: 1,
        max_count: 4,
        count_field: "crew_size",
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_size",
          label: "Crew size",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 4, readonly: false },
          display: { ...DISPLAY, group: "Crew", short_label: "Size", technical: false },
        },
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_size: { kind: "u8", value: 2 },
      crew_order: orderList(0, 1),
    };
    function Harness() {
      const [values, setValues] = useState(base);
      const highlight = useHighlight();
      return (
        <ValueRows
          schema={sizeSchema}
          base={base}
          values={values}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          notes={[
            {
              field: "crew_order",
              text: "Shared crew pointer will move to free space on save.",
              offer: null,
            },
          ]}
          errors={{}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={(field, value) => setValues((prev) => ({ ...prev, [field]: value }))}
        />
      );
    }

    render(<Harness />);
    // Shared-pointer note attached to order_field is visible outside Technical details.
    expect(screen.getByText("Shared crew pointer will move to free space on save.")).toBeTruthy();

    const sizeInput = screen.getByRole<HTMLInputElement>("textbox", { name: "Size" });
    expect(sizeInput.value).toBe("2");

    fireEvent.click(screen.getByRole("button", { name: /Add member/i }));
    // Synced size reflects live order length (3), is read-only with no Undo on Size.
    expect(sizeInput.value).toBe("3");
    expect(sizeInput.readOnly).toBe(true);
    expect(screen.queryByRole("button", { name: /Put size back/i })).toBeNull();
  });

  it("styles invalid pending member rows with danger border and styles agent badges neutrally", () => {
    expect(outcomeCss).toMatch(
      /\.crt-member-item\[data-pending\]\[data-source="you"\]:not\(\[data-invalid\]\)/,
    );
    expect(outcomeCss).toMatch(
      /\.crt-member-item\[data-pending\]\[data-source="agent"\]:not\(\[data-invalid\]\)/,
    );
    expect(outcomeCss).toMatch(/\.crt-member-item\[data-invalid\]\s*\{[^}]*box-shadow:\s*none;/);
    expect(outcomeCss).toMatch(/\.crt-value-pending\[data-source="agent"\]/);
  });

  it("keeps half-typed pointer input mounted across collapse and reopen", () => {
    const ptrSchema: EntitySchema = {
      ...RICH_SCHEMA,
      fields: [
        ...RICH_SCHEMA.fields,
        memberField(0, "addr", "Address", "Loadout", { kind: "pointer" }),
      ],
    };
    const baseWithPtr: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_0_addr: { kind: "pointer", value: 0x08000100 },
    };
    function Harness() {
      const highlight = useHighlight();
      const [rawErrs, setRawErrs] = useState<Readonly<Record<string, string>>>({});
      return (
        <ValueRows
          schema={ptrSchema}
          base={baseWithPtr}
          values={baseWithPtr}
          limits={{}}
          names={new Map()}
          memberTitles={["1. Helmsman", "2. Navigator"]}
          memberPieces={MEMBER_PIECES}
          notes={[]}
          errors={rawErrs}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={vi.fn()}
          onRawError={(name, err) =>
            setRawErrs((prev) => {
              if (err === null) {
                const { [name]: _, ...rest } = prev;
                return rest;
              }
              return { ...prev, [name]: err };
            })
          }
        />
      );
    }

    render(<Harness />);
    const firstTrigger = screen.getByRole("button", { name: /1\. Helmsman/ });
    const secondTrigger = screen.getByRole("button", { name: /2\. Navigator/ });
    const addrInput = screen.getByLabelText<HTMLInputElement>("Address");
    fireEvent.change(addrInput, { target: { value: "0xZZZ" } });

    // Collapsing member 1 preserves its raw text and surfaces the error mark on the collapsed row.
    fireEvent.click(secondTrigger);
    expect(firstTrigger.getAttribute("aria-expanded")).toBe("false");
    expect(firstTrigger.closest(".crt-member-item")?.hasAttribute("data-invalid")).toBe(true);

    // Reopening member 1 restores the exact half-typed text without losing it.
    fireEvent.click(firstTrigger);
    expect(screen.getByLabelText<HTMLInputElement>("Address").value).toBe("0xZZZ");
  });

  it("disables ↑, ↓, ×, and Add with resize_reason before preview when member_capabilities locks mutations", () => {
    const orderList = (...nums: number[]): FieldValue => ({
      kind: "list",
      value: nums.map((value) => ({ kind: "u8", value })),
    });
    const mutableSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        min_count: 1,
        max_count: 4,
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const baseFields: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    const reason = "Shared crew cannot be copied when free space is full.";
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: baseFields },
        names: {},
        limits: {},
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
        member_capabilities: {
          can_add: false,
          can_remove: false,
          can_reorder: false,
          resize_reason: reason,
        },
      },
      after: null,
      notes: [],
      error: null,
      edits: {},
    };
    const onChange = vi.fn();
    render(
      <RecordChange
        schema={mutableSchema}
        preview={preview}
        failed={null}
        values={baseFields}
        names={new Map()}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        onChange={onChange}
      />,
    );

    const addBtn = screen.getByRole<HTMLButtonElement>("button", { name: /Add member/i });
    const moveUp = screen.getByRole<HTMLButtonElement>("button", {
      name: /Move .*Navigator.* up/i,
    });
    const moveDown = screen.getByRole<HTMLButtonElement>("button", {
      name: /Move .*Helmsman.* down/i,
    });
    const removeBtn = screen.getByRole<HTMLButtonElement>("button", {
      name: /Remove .*Helmsman/i,
    });
    expect(addBtn.disabled).toBe(true);
    expect(moveUp.disabled).toBe(true);
    expect(moveDown.disabled).toBe(true);
    expect(removeBtn.disabled).toBe(true);

    // Reason is shown once visibly and linked via aria-describedby.
    expect(screen.getAllByText(reason)).toHaveLength(1);
    for (const btn of [addBtn, moveUp, moveDown, removeBtn]) {
      const descId = btn.getAttribute("aria-describedby");
      expect(descId).toBeTruthy();
      expect(document.getElementById(descId ?? "")?.textContent).toBe(reason);
    }

    // Alt+ArrowUp must not emit an order change when can_reorder is false.
    fireEvent.keyDown(screen.getByRole("button", { name: /2\. Navigator/ }), {
      key: "ArrowUp",
      altKey: true,
    });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("disables reordering between adjacent unsaved new members until saved", () => {
    const orderList = (...xs: number[]): FieldValue => ({
      kind: "list",
      value: xs.map((v) => ({ kind: "u8", value: v })),
    });
    const mutableSchema: EntitySchema = {
      ...RICH_SCHEMA,
      members: {
        ...RICH_SCHEMA.members!,
        max_count: 4,
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: null, technical: true },
        },
        ...RICH_SCHEMA.fields,
      ],
    };
    const baseFields: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1),
    };
    const editedFields: Readonly<Record<string, FieldValue>> = {
      ...RICH_BASE,
      crew_order: orderList(0, 1, 255, 255),
    };
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: baseFields },
        names: {},
        limits: {},
        outcome: {
          main: {
            picture: null,
            title: { text: "Deck Crew", field: null, label: null },
            details: [],
          },
          members: MEMBER_PIECES,
        },
      },
      after: null,
      notes: [],
      error: null,
      edits: { crew_order: orderList(0, 1, 255, 255) },
    };
    const onChange = vi.fn();
    render(
      <RecordChange
        schema={mutableSchema}
        preview={preview}
        failed={null}
        values={editedFields}
        names={new Map()}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        onChange={onChange}
      />,
    );
    const pos3Down = screen.getByRole<HTMLButtonElement>("button", {
      name: /Move .*position 3.* down/i,
    });
    const pos4Up = screen.getByRole<HTMLButtonElement>("button", {
      name: /Move .*position 4.* up/i,
    });
    const pos3Up = screen.getByRole<HTMLButtonElement>("button", {
      name: /Move .*position 3.* up/i,
    });
    expect(pos3Down.disabled).toBe(true);
    expect(pos4Up.disabled).toBe(true);
    // Moving a new member past an existing member remains enabled.
    expect(pos3Up.disabled).toBe(false);
    fireEvent.keyDown(screen.getByRole("button", { name: /4\. New member/i }), {
      key: "ArrowUp",
      altKey: true,
    });
    expect(onChange).not.toHaveBeenCalled();
  });
});
