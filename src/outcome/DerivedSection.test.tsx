// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FieldValue } from "../inspector/model";
import type { DerivedValue, EntitySchema, FieldDisplay } from "../ipc/types";
import { DerivedSection } from "./DerivedSection";
import { RecordChange } from "./RecordChange";
import type { PreviewRecord } from "./model";

afterEach(() => {
  cleanup();
  document.documentElement.removeAttribute("data-motion");
});

const DISPLAY: FieldDisplay = {
  short_label: null,
  group: "Crew",
  member: null,
  names: null,
  picture: null,
  technical: false,
};

const BEFORE_DERIVED: readonly DerivedValue[] = [
  {
    id: "trait",
    label: "Worked-out trait",
    value: "Steady",
    member: null,
    reason: "Worked out from leader name and squad flag.",
    decided_by: [
      { kind: "field", field: "name", label: "Leader name" },
      { kind: "record", record: { schema_id: "roles", id: "4" }, label: "Helmsman" },
    ],
  },
  {
    id: "default_skills",
    label: "Default skills",
    value: "Slash, Guard",
    items: [
      { text: "Slash", detail: "Blade · 70", target: { schema_id: "skills", id: "1" } },
      { text: "Guard", detail: "Shield · 0", target: { schema_id: "skills", id: "2" } },
    ],
    member: null,
    reason: "Uses default skills until custom skills are enabled.",
    decided_by: [{ kind: "field", field: "lvl", label: "Level" }],
  },
];

const AFTER_DERIVED: readonly DerivedValue[] = [
  {
    ...BEFORE_DERIVED[0]!,
    value: "Daring",
  },
  {
    ...BEFORE_DERIVED[1]!,
    value: "Slash, Bolt",
    items: [
      { text: "Slash", detail: "Blade · 70", target: { schema_id: "skills", id: "1" } },
      { text: "Bolt", detail: "Spark · 90", target: { schema_id: "skills", id: "3" } },
    ],
  },
];

describe("DerivedSection", () => {
  it("renders quietly on matte stone with reasons and decided_by links, and diffs Now vs After live", async () => {
    const onFocusField = vi.fn();
    const onJump = vi.fn();

    const { rerender } = render(
      <DerivedSection
        before={BEFORE_DERIVED}
        after={null}
        onFocusField={onFocusField}
        onJump={onJump}
      />,
    );

    const section = document.querySelector(".crt-derived");
    expect(section).toBeTruthy();
    // Never clear glass or resin sentences.
    expect(section?.getAttribute("data-state")).not.toBe("proposed");
    expect(section?.querySelector(".crt-filled")).toBeNull();

    // Shows worked-out value, plain reason, and items without change arrows when unchanged.
    expect(screen.getByText("Worked-out trait")).toBeTruthy();
    expect(screen.getByText("Steady")).toBeTruthy();
    expect(screen.getByText("Worked out from leader name and squad flag.")).toBeTruthy();
    expect(document.querySelector('[data-changed="true"]')).toBeNull();

    // Field origin calls onFocusField.
    const fieldLink = screen.getByRole("button", { name: "Leader name" });
    fireEvent.click(fieldLink);
    expect(onFocusField).toHaveBeenCalledWith("name");

    // Record origin calls onJump with ActionTooltip (no native title).
    const recordLink = screen.getByRole("button", { name: /Helmsman/ });
    expect(recordLink.hasAttribute("title")).toBe(false);
    act(() => recordLink.focus());
    expect(await screen.findByText("Open Helmsman")).toBeTruthy();
    fireEvent.click(recordLink);
    expect(onJump).toHaveBeenCalledWith({ schema_id: "roles", id: "4" }, "Helmsman");

    // DerivedListItem target calls onJump.
    const itemLink = screen.getByRole("button", { name: /Slash/ });
    fireEvent.click(itemLink);
    expect(onJump).toHaveBeenCalledWith({ schema_id: "skills", id: "1" }, "Slash");

    // Live Now -> After diff highlights changed scalar and list derived values + announces via aria-live.
    rerender(
      <DerivedSection
        before={BEFORE_DERIVED}
        after={AFTER_DERIVED}
        onFocusField={onFocusField}
        onJump={onJump}
      />,
    );

    const changedRows = document.querySelectorAll('.crt-derived-item[data-changed="true"]');
    expect(changedRows).toHaveLength(2);
    expect(screen.getByText("Steady")).toBeTruthy();
    expect(screen.getByText("Daring")).toBeTruthy();
    expect(screen.getByText("Bolt")).toBeTruthy();

    const live = section?.querySelector('[aria-live="polite"]');
    expect(live?.textContent).toContain("Worked-out trait");
    expect(live?.textContent).toContain("Daring");
  });

  it("renders per-member derived values inside open MemberAccordion and updates live in RecordChange at 390 px", () => {
    document.documentElement.setAttribute("data-motion", "reduced");
    const schema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        groups: ["Basics"],
      },
      fields: [
        {
          name: "title",
          label: "Squad title",
          field_type: { kind: "text", max_len: 16 },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: "Leader" },
        },
        {
          name: "crew_0_lvl",
          label: "Member 1 level",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 100, readonly: false },
          display: { ...DISPLAY, short_label: "Level", member: 0, member_group: "Basics" },
        },
      ],
    };

    const base: Readonly<Record<string, FieldValue>> = {
      title: { kind: "text", value: "Harbor" },
      crew_0_lvl: { kind: "u8", value: 12 },
    };
    const edited: Readonly<Record<string, FieldValue>> = {
      title: { kind: "text", value: "Storm" },
      crew_0_lvl: { kind: "u8", value: 12 },
    };

    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: base },
        names: {},
        limits: {},
        derived: [
          {
            id: "member_0_temper",
            label: "Temper",
            value: "Calm",
            member: 0,
            reason: "Worked out from squad title.",
            decided_by: [{ kind: "field", field: "title", label: "Squad title" }],
          },
        ],
        outcome: null,
      },
      after: {
        record: { schema_id: "squads", id: "0", fields: edited },
        names: {},
        limits: {},
        derived: [
          {
            id: "member_0_temper",
            label: "Temper",
            value: "Fierce",
            member: 0,
            reason: "Worked out from squad title.",
            decided_by: [{ kind: "field", field: "title", label: "Squad title" }],
          },
        ],
        outcome: null,
      },
      notes: [],
      error: null,
      edits: { title: { kind: "text", value: "Storm" } },
    };

    render(
      <div style={{ width: "390px" }}>
        <RecordChange
          schema={schema}
          preview={preview}
          failed={null}
          values={edited}
          names={new Map()}
          errors={{}}
          source="you"
          locked={false}
          saved={false}
          onChange={vi.fn()}
        />
      </div>,
    );

    // Member 1 accordion starts open and contains its worked-out Temper with live Now -> After.
    const trigger = screen.getByRole("button", { name: /Member 1/ });
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    const panel = document.getElementById(trigger.getAttribute("aria-controls") ?? "");
    expect(panel).toBeTruthy();
    const inPanel = within(panel as HTMLElement);
    expect(inPanel.getByText("Temper")).toBeTruthy();
    expect(inPanel.getByText("Calm")).toBeTruthy();
    expect(inPanel.getByText("Fierce")).toBeTruthy();
    expect(inPanel.getByText("Worked out from squad title.")).toBeTruthy();
  });

  it("clears stale before.derived when after omits derived and keeps list-only aria-live concise", () => {
    const schema: EntitySchema = {
      id: "squads",
      label: "Squads",
      fields: [
        {
          name: "custom",
          label: "Custom loadout",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: "Loadout" },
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
          fields: { custom: { kind: "bool", value: false } },
        },
        names: {},
        limits: {},
        derived: [
          {
            id: "defaults",
            label: "Default skills",
            value: "Slash, Guard",
            reason: "Uses defaults until custom skills are enabled.",
          },
        ],
        outcome: null,
      },
      // Rust omits empty derived vec via skip_serializing_if when defaults no longer apply.
      after: {
        record: {
          schema_id: "squads",
          id: "0",
          fields: { custom: { kind: "bool", value: true } },
        },
        names: {},
        limits: {},
        outcome: null,
      },
      notes: [],
      error: null,
      edits: { custom: { kind: "bool", value: true } },
    };

    render(
      <RecordChange
        schema={schema}
        preview={preview}
        failed={null}
        values={{ custom: { kind: "bool", value: true } }}
        names={new Map()}
        errors={{}}
        source="you"
        locked={false}
        saved={false}
        onChange={vi.fn()}
      />,
    );

    expect(screen.queryByText("Default skills")).toBeNull();
    expect(screen.queryByText("Slash, Guard")).toBeNull();

    // List-only change (same scalar summary, different items) must not repeat "val to val".
    cleanup();
    const sameScalarBefore: readonly DerivedValue[] = [
      {
        id: "defaults",
        label: "Default skills",
        value: "2 skills",
        items: [{ text: "Slash" }, { text: "Guard" }],
        reason: "Uses defaults.",
      },
    ];
    const sameScalarAfter: readonly DerivedValue[] = [
      {
        id: "defaults",
        label: "Default skills",
        value: "2 skills",
        items: [{ text: "Slash" }, { text: "Bolt" }],
        reason: "Uses defaults.",
      },
    ];
    render(<DerivedSection before={sameScalarBefore} after={sameScalarAfter} />);
    const live = document.querySelector('.crt-derived [aria-live="polite"]')?.textContent ?? "";
    expect(live).not.toContain("2 skills to 2 skills");
    expect(live).toContain("Bolt");
  });

  it("keeps non-listed member derived values visible on only-filtered proposals", () => {
    const schema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        groups: ["Basics"],
      },
      fields: [
        {
          name: "title",
          label: "Title",
          field_type: { kind: "text", max_len: 16 },
          constraints: { min: null, max: null, readonly: false },
          display: { ...DISPLAY, group: "Leader" },
        },
        {
          name: "crew_0_lvl",
          label: "Member 1 level",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 100, readonly: false },
          display: { ...DISPLAY, short_label: "Level", member: 0, member_group: "Basics" },
        },
        {
          name: "crew_1_lvl",
          label: "Member 2 level",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 100, readonly: false },
          display: { ...DISPLAY, short_label: "Level", member: 1, member_group: "Basics" },
        },
      ],
    };
    const base: Readonly<Record<string, FieldValue>> = {
      title: { kind: "text", value: "Harbor" },
      crew_0_lvl: { kind: "u8", value: 10 },
      crew_1_lvl: { kind: "u8", value: 12 },
    };
    const preview: PreviewRecord = {
      schema_id: "squads",
      entity_id: "0",
      before: {
        record: { schema_id: "squads", id: "0", fields: base },
        names: {},
        limits: {},
        derived: [
          { id: "m0", label: "Member 1 temper", value: "Calm", member: 0, reason: "From title." },
          { id: "m1", label: "Member 2 temper", value: "Bold", member: 1, reason: "From title." },
        ],
        outcome: null,
      },
      after: null,
      notes: [],
      error: null,
      edits: {},
    };

    render(
      <RecordChange
        schema={schema}
        preview={preview}
        failed={null}
        values={base}
        names={new Map()}
        errors={{}}
        source="agent"
        only={new Set(["title", "crew_0_lvl"])}
        locked={false}
        saved={false}
        onChange={vi.fn()}
      />,
    );

    expect(screen.getByText("Member 1 temper")).toBeTruthy();
    expect(screen.getByText("Member 2 temper")).toBeTruthy();
  });
});
