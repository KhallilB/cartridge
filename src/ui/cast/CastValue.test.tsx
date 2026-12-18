// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CastValue } from "./CastValue";

afterEach(() => {
  cleanup();
});

function ControlledCastValue({
  initial = 45,
  status = "approved",
}: {
  initial?: number | null;
  status?: "suggested" | "approved" | "sealed";
}) {
  const [val, setVal] = useState<number | null>(initial);
  return (
    <CastValue
      label="Base HP"
      value={val}
      onValueChange={setVal}
      status={status}
      min={1}
      max={255}
      step={1}
    />
  );
}

describe("CastValue", () => {
  it("composes kbui NumberField with accessible label, Counts voice, and ArrowUp/ArrowDown stepping", () => {
    render(<ControlledCastValue initial={45} status="approved" />);

    const input = screen.getByLabelText("Base HP") as HTMLInputElement;
    expect(input.value).toBe("45");
    expect(input.className).toContain("crt-voice-counts");

    fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(input.value).toBe("46");

    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(input.value).toBe("45");
  });

  it("renders clear material and non-color-only Suggested label for agent suggestions", () => {
    const { container } = render(
      <CastValue label="Attack" value={62} onValueChange={vi.fn()} status="suggested" />,
    );

    const surface = container.querySelector("[data-cast-state]");
    expect(surface?.getAttribute("data-cast-state")).toBe("clear");

    const statusBadge = screen.getByText("Suggested");
    expect(statusBadge).toBeTruthy();

    const input = screen.getByLabelText("Attack");
    const describedBy = input.getAttribute("aria-describedby") ?? "";
    expect(describedBy).toContain(statusBadge.id);
  });

  it("renders filled for approved values and sealed read-only for locked values", () => {
    const onValueChange = vi.fn();
    const { container, rerender } = render(
      <CastValue label="Speed" value={80} onValueChange={onValueChange} status="approved" />,
    );

    expect(container.querySelector("[data-cast-state]")?.getAttribute("data-cast-state")).toBe(
      "filled",
    );
    expect(screen.getByText("Decided")).toBeTruthy();

    rerender(<CastValue label="Speed" value={80} onValueChange={onValueChange} status="sealed" />);
    expect(container.querySelector("[data-cast-state]")?.getAttribute("data-cast-state")).toBe(
      "sealed",
    );
    expect(screen.getByText("Sealed")).toBeTruthy();

    const input = screen.getByLabelText("Speed") as HTMLInputElement;
    expect(input.readOnly).toBe(true);
    fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(onValueChange).not.toHaveBeenCalled();
  });
});
