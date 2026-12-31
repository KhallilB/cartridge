// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FIELD_RENDERERS } from "../inspector/fieldRenderers";
import { type FieldValue, validateFieldValue } from "../inspector/model";
import type { EntitySchema, FieldDescriptor, FieldDisplay } from "../ipc/types";
import { OrderedListField } from "./OrderedListField";
import { ValueRows } from "./ValueRows";
import type { NameEntry } from "./model";
import { useHighlight } from "./useHighlight";

afterEach(() => {
  cleanup();
  document.documentElement.removeAttribute("data-motion");
});

const DISPLAY: FieldDisplay = {
  short_label: null,
  group: "Loadout",
  member: null,
  names: "skills",
  picture: null,
  link_schema: "skills",
  technical: false,
};

const SKILLS: readonly NameEntry[] = [
  { value: 1, name: "Slash", detail: "Blade · 70" },
  { value: 2, name: "Guard", detail: "Shield · 0" },
  { value: 3, name: "Bolt", detail: "Spark · 90" },
  { value: 4, name: "Mend", detail: "Aid · 50" },
  { value: 5, name: "Dash", detail: "Swift · 40" },
  ...Array.from({ length: 14 }, (_, i) => ({
    value: i + 6,
    name: `Skill ${i + 6}`,
    detail: `Tier ${i + 1}`,
  })),
];

const SKILLS_FIELD: FieldDescriptor = {
  name: "skills",
  label: "Skills",
  field_type: {
    kind: "list",
    item_type: { kind: "u16" },
    item_constraints: { min: 1, max: 350, readonly: false },
    min_len: 1,
    max_len: 4,
    empty_value: { kind: "u16", value: 0 },
    gapless: true,
    unique: false,
  },
  constraints: { min: null, max: null, readonly: false },
  display: DISPLAY,
};

const listVal = (...nums: number[]): FieldValue => ({
  kind: "list",
  value: nums.map((value) => ({ kind: "u16", value })),
});

describe("OrderedListField", () => {
  it("renders numbered places, adds, removes, reorders by keyboard and drag, and shows NameEntry.detail in SearchableList", async () => {
    const onJump = vi.fn();
    function Harness() {
      const [val, setVal] = useState<FieldValue>(() => listVal(1, 3));
      return (
        <OrderedListField
          field={SKILLS_FIELD}
          value={val}
          names={SKILLS}
          readOnly={false}
          onChange={setVal}
          onJump={onJump}
        />
      );
    }

    render(<Harness />);

    // Numbered places 1. and 2. with current values and metadata.
    const items = screen.getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(within(items[0] as HTMLElement).getByText("1.")).toBeTruthy();
    expect(within(items[1] as HTMLElement).getByText("2.")).toBeTruthy();

    // SearchableList combobox displays NameEntry.detail and filters by detail text too.
    const firstCombo = within(items[0] as HTMLElement).getByRole<HTMLInputElement>("combobox");
    expect(firstCombo.value).toContain("Slash");
    fireEvent.focus(firstCombo);
    fireEvent.input(firstCombo, { target: { value: "Aid" }, inputType: "insertText" });
    const mendOption = await screen.findByRole("option", { name: /Mend.*Aid · 50/ });
    expect(mendOption.textContent).toContain("Aid · 50");
    fireEvent.click(mendOption);
    expect(firstCombo.value).toContain("Mend");

    // Add a 3rd item.
    fireEvent.click(screen.getByRole("button", { name: /Add/ }));
    expect(screen.getAllByRole("listitem")).toHaveLength(3);

    // Move item 2 up via button with ActionTooltip (no native title hint).
    const moveUp2 = screen.getByRole("button", { name: "Move item 2 up" });
    expect(moveUp2.hasAttribute("title")).toBe(false);
    act(() => moveUp2.focus());
    expect(await screen.findByText("Move up")).toBeTruthy();
    fireEvent.click(moveUp2);

    const afterUp = screen.getAllByRole("listitem");
    expect(
      within(afterUp[0] as HTMLElement).getByRole<HTMLInputElement>("combobox").value,
    ).toContain("Bolt");
    expect(
      within(afterUp[1] as HTMLElement).getByRole<HTMLInputElement>("combobox").value,
    ).toContain("Mend");
    // Live region announces reorder cleanly.
    const live = document.querySelector('[aria-live="polite"]');
    expect(live?.textContent).toMatch(/position 1/i);

    // Keyboard shortcut Alt+ArrowDown moves item 1 back to position 2.
    const row0Combo = within(afterUp[0] as HTMLElement).getByRole("combobox");
    fireEvent.keyDown(row0Combo, { key: "ArrowDown", altKey: true });
    const afterAlt = screen.getAllByRole("listitem");
    expect(
      within(afterAlt[0] as HTMLElement).getByRole<HTMLInputElement>("combobox").value,
    ).toContain("Mend");
    expect(
      within(afterAlt[1] as HTMLElement).getByRole<HTMLInputElement>("combobox").value,
    ).toContain("Bolt");

    // Pointer drag reorder via handle: drag row 3 (index 2) onto row 1 (index 0).
    const dragRows = screen.getAllByRole("listitem");
    dragRows.forEach((row, i) => {
      row.getBoundingClientRect = () => new DOMRect(0, i * 40, 300, 40);
    });
    const draggedName = within(dragRows[2] as HTMLElement).getByRole<HTMLInputElement>(
      "combobox",
    ).value;
    const handle2 = screen.getByRole("button", { name: "Drag item 3 to reorder" });
    fireEvent.pointerDown(handle2, { pointerId: 1, button: 0, clientY: 95 });
    fireEvent.pointerMove(handle2, { pointerId: 1, clientY: 15 });
    fireEvent.pointerUp(handle2, { pointerId: 1, clientY: 15 });

    const afterDrag = screen.getAllByRole("listitem");
    expect(within(afterDrag[0] as HTMLElement).getByRole<HTMLInputElement>("combobox").value).toBe(
      draggedName,
    );

    // Remove item 2 compacts cleanly with sequential numbering.
    fireEvent.click(screen.getByRole("button", { name: "Remove item 2" }));
    const afterRemove = screen.getAllByRole("listitem");
    expect(afterRemove).toHaveLength(2);
    expect(within(afterRemove[0] as HTMLElement).getByText("1.")).toBeTruthy();
    expect(within(afterRemove[1] as HTMLElement).getByText("2.")).toBeTruthy();

    // Jump control on linked item invokes onJump.
    const openBtn = within(afterRemove[0] as HTMLElement).getByRole("button", { name: /^Open / });
    expect(openBtn.hasAttribute("title")).toBe(false);
    fireEvent.click(openBtn);
    expect(onJump).toHaveBeenCalledTimes(1);
    expect(onJump.mock.calls[0]?.[0]?.schema_id).toBe("skills");
  });

  it("enforces min_len, max_len, gapless, unique, and keeps unusual-choice notes non-blocking", () => {
    const uniqueField: FieldDescriptor = {
      ...SKILLS_FIELD,
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 350, readonly: false },
        min_len: 1,
        max_len: 2,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
        unique: true,
      },
    };

    // Single item: cannot remove below min_len = 1.
    function Harness() {
      const [val, setVal] = useState<FieldValue>(() => listVal(1));
      const highlight = useHighlight();
      const err = validateFieldValue(uniqueField, val) ?? undefined;
      const schema: EntitySchema = { id: "squads", label: "Squads", fields: [uniqueField] };
      return (
        <ValueRows
          schema={schema}
          base={{ skills: listVal(1) }}
          values={{ skills: val }}
          limits={{}}
          names={new Map([["skills", SKILLS]])}
          memberTitles={[]}
          notes={[
            {
              field: "skills",
              text: "Unusual choice for this role, still allowed.",
              offer: null,
            },
          ]}
          errors={err ? { skills: err } : {}}
          source="you"
          locked={false}
          highlight={highlight}
          onChange={(_f, next) => setVal(next)}
        />
      );
    }

    render(<Harness />);

    const remove1 = screen.getByRole<HTMLButtonElement>("button", { name: "Remove item 1" });
    expect(remove1.disabled).toBe(true);

    // Unusual-choice OutcomeNote is visible and does not mark the row invalid.
    expect(screen.getByText("Unusual choice for this role, still allowed.")).toBeTruthy();
    const row = document.querySelector('[data-field="skills"]');
    expect(row?.hasAttribute("data-invalid")).toBe(false);

    // Adding reaches max_len = 2 and picks a distinct value when unique = true.
    const addBtn = screen.getByRole<HTMLButtonElement>("button", { name: /Add/ });
    expect(addBtn.disabled).toBe(false);
    fireEvent.click(addBtn);
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
    expect(addBtn.disabled).toBe(true);
    // Distinct item was chosen, so still valid.
    expect(row?.hasAttribute("data-invalid")).toBe(false);

    // Validate gapless, duplicate, and item bounds via validateFieldValue + inline error display.
    expect(validateFieldValue(uniqueField, listVal(1, 1))).toBe("Items must be distinct");
    expect(validateFieldValue(uniqueField, listVal(0, 1))).toBe(
      "Can't leave an empty slot before another item",
    );
    expect(validateFieldValue(uniqueField, listVal(999))).toBe("Must be 1 to 350");

    // FIELD_RENDERERS.list renders the interactive OrderedListField instead of a read-only span.
    cleanup();
    const onChange = vi.fn();
    render(
      FIELD_RENDERERS.list({
        field: uniqueField,
        value: listVal(1, 1),
        error: "Items must be distinct",
        readOnly: false,
        onChange,
      }),
    );
    expect(screen.getByRole("alert").textContent).toBe("Items must be distinct");
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
  });

  it("works cleanly at 390 px width with reduced motion enabled", async () => {
    document.documentElement.setAttribute("data-motion", "reduced");
    function Harness() {
      const [val, setVal] = useState<FieldValue>(() => listVal(1, 2));
      return (
        <div style={{ width: "390px" }}>
          <OrderedListField
            field={SKILLS_FIELD}
            value={val}
            names={SKILLS}
            readOnly={false}
            onChange={setVal}
          />
        </div>
      );
    }

    render(<Harness />);
    const moveDown = screen.getByRole("button", { name: "Move item 1 down" });
    moveDown.focus();
    expect(document.activeElement).toBe(moveDown);
    fireEvent.click(moveDown);

    await waitFor(() => {
      const items = screen.getAllByRole("listitem");
      expect(
        within(items[0] as HTMLElement).getByRole<HTMLInputElement>("combobox").value,
      ).toContain("Guard");
    });
    // Zero native title attributes anywhere in the list editor.
    expect(document.querySelectorAll("[title]")).toHaveLength(0);
  });

  it("supports pointer drag reorder via the drag handle", () => {
    function Harness() {
      const [val, setVal] = useState<FieldValue>(() => listVal(1, 2, 3));
      return (
        <OrderedListField
          field={SKILLS_FIELD}
          value={val}
          names={SKILLS}
          readOnly={false}
          onChange={setVal}
        />
      );
    }

    render(<Harness />);
    const rows = screen.getAllByRole("listitem");
    rows.forEach((row, i) => {
      row.getBoundingClientRect = () => new DOMRect(0, i * 40, 300, 40);
    });

    const handle0 = screen.getByRole("button", { name: "Drag item 1 to reorder" });
    fireEvent.pointerDown(handle0, { pointerId: 1, clientY: 15 });
    fireEvent.pointerMove(handle0, { pointerId: 1, clientY: 95 });
    fireEvent.pointerUp(handle0, { pointerId: 1, clientY: 95 });

    const reordered = screen.getAllByRole("listitem");
    expect(
      within(reordered[2] as HTMLElement).getByRole<HTMLInputElement>("combobox").value,
    ).toContain("Slash");

    // Uses pointer capture without competing HTML5 draggable="true" on <li>, and ignores right-click.
    expect(reordered[0]?.getAttribute("draggable")).toBeNull();
    const handle0Again = screen.getByRole("button", { name: "Drag item 1 to reorder" });
    fireEvent.pointerDown(handle0Again, { pointerId: 2, button: 2, clientY: 15 });
    fireEvent.pointerMove(handle0Again, { pointerId: 2, clientY: 95 });
    fireEvent.pointerUp(handle0Again, { pointerId: 2, clientY: 95 });
    expect(
      within(screen.getAllByRole("listitem")[0] as HTMLElement).getByRole<HTMLInputElement>(
        "combobox",
      ).value,
    ).toContain("Guard");
  });

  it("disables already-chosen options in SearchableList when unique is true", async () => {
    const uniqueField: FieldDescriptor = {
      ...SKILLS_FIELD,
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 350, readonly: false },
        min_len: 1,
        max_len: 4,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
        unique: true,
      },
    };
    render(
      <OrderedListField
        field={uniqueField}
        value={listVal(1, 3)}
        names={SKILLS}
        readOnly={false}
        onChange={vi.fn()}
      />,
    );

    const rows = screen.getAllByRole("listitem");
    const row0Combo = within(rows[0] as HTMLElement).getByRole<HTMLInputElement>("combobox");
    fireEvent.click(
      within(rows[0] as HTMLElement).getByRole("button", { name: /Toggle Skills 1 options/ }),
    );
    const boltOption = await screen.findByRole("option", { name: /Bolt/ });
    expect(boltOption.getAttribute("aria-disabled")).toBe("true");
    // Own current option remains enabled.
    const slashOption = await screen.findByRole("option", { name: /Slash/ });
    expect(slashOption.getAttribute("aria-disabled")).not.toBe("true");
    expect(row0Combo.value).toContain("Slash");
  });

  it("ignores stray pointerUp without active drag and restores focus on item removal", async () => {
    const optionalField: FieldDescriptor = {
      ...SKILLS_FIELD,
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 350, readonly: false },
        min_len: 0,
        max_len: 4,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
      },
    };
    function Harness() {
      const [val, setVal] = useState<FieldValue>(() => listVal(1, 2));
      return (
        <OrderedListField
          field={optionalField}
          value={val}
          names={SKILLS}
          readOnly={false}
          onChange={setVal}
        />
      );
    }

    render(<Harness />);
    const handle0 = screen.getByRole("button", { name: "Drag item 1 to reorder" });
    const releaseSpy = vi.fn(() => {
      throw new DOMException("No active pointer", "NotFoundError");
    });
    handle0.releasePointerCapture = releaseSpy;
    handle0.hasPointerCapture = () => false;

    // Stray pointerUp without pointerDown must not call releasePointerCapture or throw.
    expect(() => fireEvent.pointerUp(handle0, { pointerId: 9, clientY: 10 })).not.toThrow();
    expect(releaseSpy).not.toHaveBeenCalled();

    // Removing the last item restores focus to the previous remaining row's control.
    const remove2 = screen.getByRole("button", { name: "Remove item 2" });
    remove2.focus();
    fireEvent.click(remove2);
    await waitFor(() => {
      const remaining = screen.getAllByRole("listitem");
      expect(remaining).toHaveLength(1);
      const combo = within(remaining[0] as HTMLElement).getByRole("combobox");
      expect(document.activeElement).toBe(combo);
    });

    // Removing the final item focuses the Add button instead of dropping focus to body.
    fireEvent.click(screen.getByRole("button", { name: "Remove item 1" }));
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Add" }));
    });
  });

  it("renders editable controls for scaled_int and pointer list items", () => {
    const scaledList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "ratings",
      label: "Ratings",
      field_type: {
        kind: "list",
        item_type: { kind: "scaled_int", storage: "u8", raw_max: 255, display_max: 31 },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const onChange = vi.fn();
    render(
      <OrderedListField
        field={scaledList}
        value={{ kind: "list", value: [{ kind: "scaled_int", value: { display: 10, raw: 83 } }] }}
        readOnly={false}
        onChange={onChange}
      />,
    );
    const box = screen.getByRole<HTMLInputElement>("textbox", { name: "Ratings 1" });
    expect(box.value).toBe("10");
    fireEvent.change(box, { target: { value: "20" } });
    fireEvent.blur(box);
    expect(onChange).toHaveBeenCalledWith({
      kind: "list",
      value: [{ kind: "scaled_int", value: { display: 20 } }],
    });
  });

  it("propagates raw parse errors from pointer list items under the parent list field", () => {
    const ptrList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "addrs",
      label: "Addresses",
      field_type: {
        kind: "list",
        item_type: { kind: "pointer" },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const onRawError = vi.fn();
    render(
      <OrderedListField
        field={ptrList}
        value={{ kind: "list", value: [{ kind: "pointer", value: 0x08000100 }] }}
        readOnly={false}
        onChange={vi.fn()}
        onRawError={onRawError}
      />,
    );
    const input = screen.getByLabelText("Addresses 1");
    fireEvent.change(input, { target: { value: "0xZZZ" } });
    expect(onRawError).toHaveBeenLastCalledWith("addrs", expect.any(String));
    fireEvent.change(input, { target: { value: "0x08000200" } });
    expect(onRawError).toHaveBeenLastCalledWith("addrs", null);
  });

  it("preserves half-typed pointer input text and error when reordering list items", () => {
    const ptrList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "addrs",
      label: "Addresses",
      field_type: {
        kind: "list",
        item_type: { kind: "pointer" },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const onRawError = vi.fn();
    function Harness() {
      const [val, setVal] = useState<FieldValue>({
        kind: "list",
        value: [
          { kind: "pointer", value: 0x08000100 },
          { kind: "pointer", value: 0x08000200 },
        ],
      });
      return (
        <OrderedListField
          field={ptrList}
          value={val}
          readOnly={false}
          onChange={setVal}
          onRawError={onRawError}
        />
      );
    }
    render(<Harness />);
    const first = screen.getByLabelText<HTMLInputElement>("Addresses 1");
    fireEvent.change(first, { target: { value: "0xZZZ" } });
    expect(onRawError).toHaveBeenLastCalledWith("addrs", expect.any(String));

    // Move item 1 down to position 2: its half-typed text and raw error must travel with it.
    fireEvent.click(screen.getByRole("button", { name: "Move item 1 down" }));
    expect(screen.getByLabelText<HTMLInputElement>("Addresses 2").value).toBe("0xZZZ");
    expect(onRawError).toHaveBeenLastCalledWith("addrs", expect.any(String));
  });

  it("allows editing newly added entity_ref list items", () => {
    const refList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "targets",
      label: "Targets",
      field_type: {
        kind: "list",
        item_type: { kind: "entity_ref", target_schema: "trainers" },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const onChange = vi.fn();
    render(
      <OrderedListField
        field={refList}
        value={{ kind: "list", value: [{ kind: "entity_ref", value: "" }] }}
        readOnly={false}
        onChange={onChange}
      />,
    );
    fireEvent.change(screen.getByLabelText("Targets 1"), { target: { value: "42" } });
    expect(onChange).toHaveBeenCalledWith({
      kind: "list",
      value: [{ kind: "entity_ref", value: "42" }],
    });
  });

  it("only shows an item that was already linked, where nothing can look it up", () => {
    const refList: FieldDescriptor = {
      ...SKILLS_FIELD,
      field_type: {
        kind: "list",
        item_type: { kind: "entity_ref", target_schema: "trainers" },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const refs = (...ids: string[]): FieldValue => ({
      kind: "list",
      value: ids.map((value) => ({ kind: "entity_ref", value })),
    });
    const onChange = vi.fn();
    render(
      <OrderedListField
        field={refList}
        base={refs("7")}
        value={refs("7", "42")}
        readOnly={false}
        onChange={onChange}
      />,
    );
    const [linked, typed] = [1, 2].map((n) =>
      screen.getByLabelText<HTMLInputElement>(`Skills ${n}`),
    );
    expect([linked?.readOnly, typed?.readOnly]).toEqual([true, false]);
    expect(typed?.value).toBe("42");
  });

  it("keeps each scaled_int list item's original raw baseline attached across reorder", () => {
    const scaledList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "ratings",
      label: "Ratings",
      field_type: {
        kind: "list",
        item_type: { kind: "scaled_int", storage: "u16", raw_max: 1000, display_max: 100 },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const base: FieldValue = {
      kind: "list",
      value: [
        { kind: "scaled_int", value: { display: 0, raw: 1 } },
        { kind: "scaled_int", value: { display: 0, raw: 2 } },
      ],
    };
    let latest: FieldValue = base;
    function Harness() {
      const [val, setVal] = useState<FieldValue>(base);
      return (
        <OrderedListField
          field={scaledList}
          value={val}
          base={base}
          readOnly={false}
          onChange={(next) => {
            latest = next;
            setVal(next);
          }}
        />
      );
    }
    render(<Harness />);
    // Move item 2 (raw 2) to position 1, edit its display to 1, then back to 0: raw must stay 2.
    fireEvent.click(screen.getByRole("button", { name: "Move item 2 up" }));
    const first = screen.getByRole<HTMLInputElement>("textbox", { name: "Ratings 1" });
    fireEvent.change(first, { target: { value: "1" } });
    fireEvent.blur(first);
    fireEvent.change(first, { target: { value: "0" } });
    fireEvent.blur(first);
    expect(latest).toEqual({
      kind: "list",
      value: [
        { kind: "scaled_int", value: { display: 0, raw: 2 } },
        { kind: "scaled_int", value: { display: 0, raw: 1 } },
      ],
    });
  });

  it("preserves half-typed pointer input across semantically equivalent baseline object refreshes", () => {
    const ptrList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "addrs",
      label: "Addresses",
      field_type: {
        kind: "list",
        item_type: { kind: "pointer" },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
      },
    };
    const makeBase = (): FieldValue => ({
      kind: "list",
      value: [{ kind: "pointer", value: 0x08000100 }],
    });
    const { rerender } = render(
      <OrderedListField
        field={ptrList}
        value={makeBase()}
        base={makeBase()}
        readOnly={false}
        onChange={vi.fn()}
      />,
    );
    const input = screen.getByLabelText<HTMLInputElement>("Addresses 1");
    fireEvent.change(input, { target: { value: "0xZZZ" } });

    // Re-render with a fresh but semantically equal base object (as usePreview produces).
    rerender(
      <OrderedListField
        field={ptrList}
        value={makeBase()}
        base={makeBase()}
        readOnly={false}
        onChange={vi.fn()}
      />,
    );
    expect(screen.getByLabelText<HTMLInputElement>("Addresses 1").value).toBe("0xZZZ");
  });

  it("keeps item editors read-only when item_constraints.readonly is true while list remains reorderable", () => {
    const lockedItems: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "tags",
      label: "Tags",
      field_type: {
        kind: "list",
        item_type: { kind: "text", max_len: 12 },
        item_constraints: { min: null, max: null, readonly: true },
        min_len: 1,
        max_len: 3,
      },
    };
    const onChange = vi.fn();
    render(
      <OrderedListField
        field={lockedItems}
        value={{
          kind: "list",
          value: [
            { kind: "text", value: "Alpha" },
            { kind: "text", value: "Beta" },
          ],
        }}
        readOnly={false}
        onChange={onChange}
      />,
    );
    const input = screen.getByLabelText<HTMLInputElement>("Tags 1");
    expect(input.readOnly).toBe(true);
    fireEvent.change(input, { target: { value: "Gamma" } });
    expect(onChange).not.toHaveBeenCalled();
    // Structural reorder remains enabled on the writable parent list.
    fireEvent.click(screen.getByRole("button", { name: "Move item 1 down" }));
    expect(onChange).toHaveBeenCalledWith({
      kind: "list",
      value: [
        { kind: "text", value: "Beta" },
        { kind: "text", value: "Alpha" },
      ],
    });
  });

  it("preserves restored scaled_int raw values after unmount and remount with a reordered draft", () => {
    const scaledList: FieldDescriptor = {
      ...SKILLS_FIELD,
      name: "ratings",
      label: "Ratings",
      field_type: {
        kind: "list",
        item_type: { kind: "scaled_int", storage: "u16", raw_max: 1000, display_max: 100 },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 1,
        max_len: 3,
      },
    };
    const base: FieldValue = {
      kind: "list",
      value: [
        { kind: "scaled_int", value: { display: 0, raw: 1 } },
        { kind: "scaled_int", value: { display: 0, raw: 2 } },
      ],
    };
    const restoredDraft: FieldValue = {
      kind: "list",
      value: [
        { kind: "scaled_int", value: { display: 0, raw: 2 } },
        { kind: "scaled_int", value: { display: 0, raw: 1 } },
      ],
    };
    const onChange = vi.fn();
    function Harness() {
      const [val, setVal] = useState<FieldValue>(restoredDraft);
      return (
        <OrderedListField
          field={scaledList}
          value={val}
          base={base}
          readOnly={false}
          onChange={(next) => {
            onChange(next);
            setVal(next);
          }}
        />
      );
    }
    render(<Harness />);
    const first = screen.getByRole<HTMLInputElement>("textbox", { name: "Ratings 1" });
    fireEvent.change(first, { target: { value: "1" } });
    fireEvent.blur(first);
    fireEvent.change(first, { target: { value: "0" } });
    fireEvent.blur(first);
    expect(onChange).toHaveBeenLastCalledWith({
      kind: "list",
      value: [
        { kind: "scaled_int", value: { display: 0, raw: 2 } },
        { kind: "scaled_int", value: { display: 0, raw: 1 } },
      ],
    });
  });
});
