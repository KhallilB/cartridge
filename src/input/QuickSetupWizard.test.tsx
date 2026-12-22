// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QuickSetupWizard } from "./QuickSetupWizard";
import { GamepadInputSource } from "./gamepad";

const FRAME_MS = 16;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function setup() {
  const pressed = new Set<number>();
  const pad = () =>
    ({
      id: "Pad",
      connected: true,
      axes: [0, 0],
      buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: pressed.has(i) })),
    }) as unknown as Gamepad;
  const onAssign = vi.fn();
  const onCancel = vi.fn();
  render(
    <QuickSetupWizard
      gamepad={new GamepadInputSource({ getGamepads: () => [pad()] })}
      onAssign={onAssign}
      onFinish={vi.fn()}
      onCancel={onCancel}
    />,
  );
  // One act per frame, so React applies each step before the next poll.
  const frames = async () => {
    for (let i = 0; i < 5; i += 1) {
      await act(async () => void (await vi.advanceTimersByTimeAsync(FRAME_MS)));
    }
  };
  return { pressed, onAssign, onCancel, frames };
}

describe("QuickSetupWizard", () => {
  it("binds one action per press, however long the button is held", async () => {
    const { pressed, onAssign, frames } = setup();
    await frames();
    pressed.add(3);
    await frames();
    expect(onAssign.mock.calls).toEqual([["Up", { kind: "button", index: 3 }]]);

    pressed.clear();
    await frames();
    pressed.add(3);
    await frames();
    expect(onAssign).toHaveBeenLastCalledWith("Down", { kind: "button", index: 3 });
    expect(onAssign).toHaveBeenCalledTimes(2);
  });

  it("leaves Tab, and Enter or Space on a focused button, to keyboard navigation", () => {
    const { onAssign } = setup();
    expect(fireEvent.keyDown(document.activeElement ?? window, { code: "Tab" })).toBe(true);

    const skip = screen.getByRole("button", { name: "Skip" });
    skip.focus();
    expect(fireEvent.keyDown(skip, { code: "Enter" })).toBe(true);
    expect(fireEvent.keyDown(skip, { code: "Space" })).toBe(true);
    expect(onAssign).not.toHaveBeenCalled();
  });

  it("moves back on Shift+Tab, but still binds Shift pressed alone", () => {
    const { onAssign } = setup();
    const target = document.activeElement ?? window;
    fireEvent.keyDown(target, { code: "ShiftLeft" });
    fireEvent.keyDown(target, { code: "Tab", shiftKey: true });
    fireEvent.keyUp(target, { code: "ShiftLeft" });
    expect(onAssign).not.toHaveBeenCalled();

    fireEvent.keyDown(target, { code: "ShiftLeft" });
    fireEvent.keyUp(target, { code: "ShiftLeft" });
    expect(onAssign.mock.calls).toEqual([["Up", { kind: "key", code: "ShiftLeft" }]]);
  });

  it("ignores shortcuts and keys it could not save", () => {
    const { onAssign } = setup();
    const target = document.activeElement ?? window;
    expect(fireEvent.keyDown(target, { code: "MetaLeft", metaKey: true })).toBe(true);
    expect(fireEvent.keyDown(target, { code: "KeyR", metaKey: true })).toBe(true);
    fireEvent.keyDown(target, { code: "ControlLeft", ctrlKey: true });
    fireEvent.keyDown(target, { code: "AltLeft", altKey: true });
    fireEvent.keyDown(target, { code: "" });
    fireEvent.keyDown(target, { code: "ShiftLeft", metaKey: true, shiftKey: true });
    fireEvent.keyUp(target, { code: "ShiftLeft", metaKey: true });
    expect(onAssign).not.toHaveBeenCalled();
  });

  it("can still bind Enter after a wizard button was used", () => {
    const { onAssign } = setup();
    const skip = screen.getByRole("button", { name: "Skip" });
    skip.focus();
    fireEvent.click(skip);

    fireEvent.keyDown(document.activeElement ?? window, { code: "Enter" });
    expect(onAssign).toHaveBeenCalledWith("Down", { kind: "key", code: "Enter" });
  });
});
