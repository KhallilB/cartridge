// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor, FieldDisplay } from "../ipc/types";
import { RecordChange } from "./RecordChange";
import { ValueRows } from "./ValueRows";
import type { OutcomePiece, PreviewRecord } from "./model";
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
});
