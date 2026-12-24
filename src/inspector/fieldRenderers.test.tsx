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
});
