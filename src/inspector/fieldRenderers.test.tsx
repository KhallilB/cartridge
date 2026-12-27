// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { FieldDescriptor } from "../ipc/types";
import { FIELD_RENDERERS } from "./fieldRenderers";
import type { FieldValue } from "./model";

afterEach(() => {
  cleanup();
});

const PTR_FIELD: FieldDescriptor = {
  name: "entry_ptr",
  label: "Entry Pointer",
  field_type: { kind: "pointer" },
  constraints: { min: null, max: null, readonly: false },
};

const BYTES_FIELD: FieldDescriptor = {
  name: "magic",
  label: "Magic Bytes",
  field_type: { kind: "bytes", len: 2 },
  constraints: { min: null, max: null, readonly: false },
};

function ControlledField({ field, initial }: { field: FieldDescriptor; initial: FieldValue }) {
  const [val, setVal] = useState<FieldValue>(initial);
  return (
    <div>
      {FIELD_RENDERERS[field.field_type.kind]({
        field,
        value: val,
        readOnly: false,
        onChange: setVal,
      })}
      <button type="button" onClick={() => setVal(initial)}>
        Reset
      </button>
    </div>
  );
}

describe("a number below zero", () => {
  const PACE: FieldDescriptor = {
    name: "pace",
    label: "Pace",
    field_type: { kind: "i8" },
    constraints: { min: -20, max: 20, readonly: false },
  };
  const box = () => screen.getByLabelText<HTMLInputElement>("Pace");

  it("can be typed a key at a time, starting with the minus", () => {
    const onChange = vi.fn();
    const value: FieldValue = { kind: "i8", value: 4 };
    render(FIELD_RENDERERS.i8({ field: PACE, value, readOnly: false, onChange }));
    expect(fireEvent.keyDown(box(), { key: "-" })).toBe(true);
    fireEvent.change(box(), { target: { value: "-" } });
    expect(box().value).toBe("-");
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.change(box(), { target: { value: "-3" } });
    expect(onChange).toHaveBeenLastCalledWith({ kind: "i8", value: -3 });
  });

  it("goes back to its value when only a minus is left behind", () => {
    render(<ControlledField field={PACE} initial={{ kind: "i8", value: 4 }} />);
    act(() => box().focus());
    fireEvent.change(box(), { target: { value: "-" } });
    act(() => box().blur());
    expect(box().value).toBe("4");
  });

  it("is reached by stepping down past zero, and stops at its limit", () => {
    render(<ControlledField field={PACE} initial={{ kind: "i8", value: 1 }} />);
    const press = (key: string) => fireEvent.keyDown(box(), { key });
    press("ArrowDown");
    press("ArrowDown");
    expect(box().value).toBe("-1");
    press("Home");
    press("ArrowDown");
    expect(box().value).toBe("-20");
  });
});

describe("fieldRenderers raw hex buffer preservation", () => {
  it("preserves raw pointer text across character-by-character typing and normalizes on blur or external reset", () => {
    render(<ControlledField field={PTR_FIELD} initial={{ kind: "pointer", value: 0x080000c0 }} />);
    const input = screen.getByLabelText("Entry Pointer") as HTMLInputElement;
    expect(input.value).toBe("0x080000C0");

    fireEvent.change(input, { target: { value: "8" } });
    expect(input.value).toBe("8");

    fireEvent.change(input, { target: { value: "80" } });
    expect(input.value).toBe("80");

    fireEvent.change(input, { target: { value: "0x08001234" } });
    expect(input.value).toBe("0x08001234");

    fireEvent.change(input, { target: { value: "80" } });
    fireEvent.blur(input);
    expect(input.value).toBe("0x00000080");

    fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    expect(input.value).toBe("0x080000C0");
  });

  it("preserves raw bytes text while typing and normalizes on blur", () => {
    render(
      <ControlledField field={BYTES_FIELD} initial={{ kind: "bytes", value: [0xde, 0xad] }} />,
    );
    const input = screen.getByLabelText("Magic Bytes") as HTMLInputElement;
    expect(input.value).toBe("DE AD");

    fireEvent.change(input, { target: { value: "cafe" } });
    expect(input.value).toBe("cafe");

    fireEvent.blur(input);
    expect(input.value).toBe("CA FE");
  });

  it("clears raw hex errors when ParsedInput unmounts (e.g. collapsing a member)", () => {
    const onRawError = vi.fn();
    const { unmount } = render(
      FIELD_RENDERERS.pointer({
        field: PTR_FIELD,
        value: { kind: "pointer", value: 0x080000c0 },
        readOnly: false,
        onChange: vi.fn(),
        onRawError,
      }),
    );
    const input = screen.getByLabelText("Entry Pointer") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "zzzz" } });
    expect(onRawError).toHaveBeenLastCalledWith("entry_ptr", "Not a hex number");

    unmount();
    expect(onRawError).toHaveBeenLastCalledWith("entry_ptr", null);
  });
});

describe("ScaledIntBox", () => {
  const STRENGTH: FieldDescriptor = {
    name: "strength",
    label: "Strength",
    field_type: { kind: "scaled_int", storage: "u16", raw_max: 255, display_max: 31 },
    constraints: { min: null, max: null, readonly: false },
  };

  it("edits on display scale and leaves unchanged raw value untouched when reverted", () => {
    const base: FieldValue = { kind: "scaled_int", value: { display: 12, raw: 100 } };
    const onChange = vi.fn();
    function Harness() {
      const [val, setVal] = useState<FieldValue>(base);
      return FIELD_RENDERERS.scaled_int({
        field: STRENGTH,
        value: val,
        base,
        readOnly: false,
        onChange: (next) => {
          onChange(next);
          setVal(next);
        },
      });
    }
    render(<Harness />);
    const input = screen.getByLabelText<HTMLInputElement>("Strength");
    expect(input.value).toBe("12");

    fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(onChange).toHaveBeenLastCalledWith({ kind: "scaled_int", value: { display: 13 } });

    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(onChange).toHaveBeenLastCalledWith({
      kind: "scaled_int",
      value: { display: 12, raw: 100 },
    });
  });

  it("shows out-of-scale raw > raw_max honestly without guessing and surfaces inline errors", () => {
    const onChange = vi.fn();
    render(
      FIELD_RENDERERS.scaled_int({
        field: STRENGTH,
        value: { kind: "scaled_int", value: { display: null, raw: 300 } },
        error: "Raw value must be 0 to 255",
        readOnly: false,
        onChange,
      }),
    );
    expect(screen.getByText("300")).toBeTruthy();
    expect(screen.getByText(/above 255/i)).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain("Raw value must be 0 to 255");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  });
});

describe("BitsetField", () => {
  const CERTS: FieldDescriptor = {
    name: "certs",
    label: "Certifications",
    field_type: {
      kind: "bitset",
      bits: [
        { bit: 0, label: "Helm", description: "Can steer" },
        { bit: 1, label: "Engine" },
        { bit: 2, label: "Radio" },
      ],
      min_selected: 1,
      max_selected: 2,
    },
    constraints: { min: null, max: null, readonly: false },
  };

  it("toggles named switches, preserves undeclared bits, and shows inline error", () => {
    const onChange = vi.fn();
    // Bit 7 (128) is an undeclared bit that must be preserved across edits.
    const { rerender } = render(
      FIELD_RENDERERS.bitset({
        field: CERTS,
        value: { kind: "bitset", value: 0b1000_0001 },
        readOnly: false,
        onChange,
      }),
    );
    expect(screen.getByText(/1 of 3/i)).toBeTruthy();
    const engine = screen.getByRole("switch", { name: "Engine" });
    fireEvent.click(engine);
    expect(onChange).toHaveBeenLastCalledWith({ kind: "bitset", value: 0b1000_0011 });

    rerender(
      FIELD_RENDERERS.bitset({
        field: CERTS,
        value: { kind: "bitset", value: 0 },
        error: "Choose at least 1",
        readOnly: false,
        onChange,
      }),
    );
    expect(screen.getByRole("alert").textContent).toContain("Choose at least 1");
  });
});
