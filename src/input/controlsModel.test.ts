import { describe, expect, it } from "vitest";
import {
  WIZARD_SEQUENCE,
  applyBinding,
  detectGamepadCapture,
  findConflict,
  formatKeyCode,
  resetScope,
  updateScopeProfile,
} from "./controlsModel";
import { GamepadInputSource, KeyboardInputSource } from "./gamepad";
import {
  DEFAULT_GLOBAL_PROFILE,
  XBOX_AB_BUTTONS,
  createEmptyProfileStore,
  loadProfileStore,
  resolveProfile,
  saveProfileStore,
} from "./profiles";
import { type CapturedInput, GBA_KEY_BITS } from "./types";

function makePad(buttonsPressed: number[] = [], axes: number[] = [0, 0, 0, 0]): Gamepad {
  const buttons = Array.from({ length: 16 }, (_, i) => ({
    pressed: buttonsPressed.includes(i),
    touched: buttonsPressed.includes(i),
    value: buttonsPressed.includes(i) ? 1 : 0,
  }));
  return {
    id: "Test Pad",
    index: 0,
    connected: true,
    mapping: "standard",
    timestamp: 0,
    axes,
    buttons,
    hapticActuators: [],
    vibrationActuator: null,
  } as unknown as Gamepad;
}

describe("controlsModel", () => {
  it("steps through all 10 GBA buttons in wizard order", () => {
    expect(WIZARD_SEQUENCE).toEqual([
      "Up",
      "Down",
      "Left",
      "Right",
      "A",
      "B",
      "L",
      "R",
      "Start",
      "Select",
    ]);
  });

  it("detects gamepad button press or axis crossing > 0.6", () => {
    expect(detectGamepadCapture(null)).toBeNull();
    expect(detectGamepadCapture(makePad([], [0.59, -0.6]))).toBeNull();
    expect(detectGamepadCapture(makePad([2]))).toEqual({ kind: "button", index: 2 });
    expect(detectGamepadCapture(makePad([], [0, 0.75]))).toEqual({
      kind: "axis",
      axis: 1,
      dir: 1,
    });
    expect(detectGamepadCapture(makePad([], [-0.8, 0]))).toEqual({
      kind: "axis",
      axis: 0,
      dir: -1,
    });
  });

  it("finds conflicts for keyboard, button, and axis bindings", () => {
    expect(findConflict(DEFAULT_GLOBAL_PROFILE, "A", { kind: "key", code: "KeyZ" })).toBe("B");
    expect(findConflict(DEFAULT_GLOBAL_PROFILE, "A", { kind: "key", code: "KeyX" })).toBeNull();
    expect(findConflict(DEFAULT_GLOBAL_PROFILE, "A", { kind: "button", index: 0 })).toBe("B");
    expect(findConflict(DEFAULT_GLOBAL_PROFILE, "A", { kind: "button", index: 1 })).toBeNull();

    const withAxis = {
      ...DEFAULT_GLOBAL_PROFILE,
      gamepadAxes: { Up: { axis: 1, dir: -1 as const } },
    };
    expect(findConflict(withAxis, "Down", { kind: "axis", axis: 1, dir: -1 })).toBe("Up");
  });

  it("swaps conflicting bindings within the selected scope", () => {
    const base = createEmptyProfileStore();
    const swapped = applyBinding(
      base,
      "global",
      null,
      null,
      "A",
      { kind: "key", code: "KeyZ" },
      "swap",
    );
    expect(swapped.global.keyboard.A).toBe("KeyZ");
    expect(swapped.global.keyboard.B).toBe("KeyX");
  });

  it.each<{ name: string; input: CapturedInput; pad: Gamepad | null }>([
    { name: "key", input: { kind: "key", code: "KeyQ" }, pad: null },
    { name: "button", input: { kind: "button", index: 7 }, pad: makePad([7]) },
    { name: "stick", input: { kind: "axis", axis: 3, dir: 1 }, pad: makePad([], [0, 0, 0, 1]) },
  ])("replace leaves a $name on the chosen action only, after a reload too", ({ input, pad }) => {
    // Both B and L hold the input in the global scope, below the one being edited.
    const shared = { axis: 3, dir: 1 } as const;
    const base = updateScopeProfile(createEmptyProfileStore(), "global", null, null, {
      keyboard: { B: "KeyQ", L: "KeyQ" },
      gamepadButtons: { B: 7, L: 7 },
      gamepadAxes: { B: shared, L: shared },
    });
    let saved: string | null = null;
    const storage = {
      getItem: () => saved,
      setItem: (_: string, value: string) => {
        saved = value;
      },
    };
    saveProfileStore(
      applyBinding(base, "controller", "Test Pad", null, "A", input, "replace"),
      storage,
    );

    const keyboard = new KeyboardInputSource();
    if (input.kind === "key") keyboard.keyDown(input.code);
    const gamepad = new GamepadInputSource({ getGamepads: () => [pad] });
    const profile = resolveProfile(loadProfileStore(storage), "Test Pad", null);
    expect(keyboard.poll(profile).mask | gamepad.poll(profile).mask).toBe(GBA_KEY_BITS.A);
  });

  it("replace clears an action that shares the stick the chosen action already has", () => {
    const right = { axis: 3, dir: 1 } as const;
    const base = updateScopeProfile(createEmptyProfileStore(), "global", null, null, {
      gamepadAxes: { A: right, B: right },
    });
    const input = { kind: "axis", ...right } as const;
    const next = applyBinding(base, "global", null, null, "A", input, "replace");
    expect(next.global.gamepadAxes).toEqual({ A: right, B: null });
  });

  it("swaps stick bindings, keeping the ones set in a lower scope", () => {
    const base = updateScopeProfile(createEmptyProfileStore(), "global", null, null, {
      gamepadAxes: { A: { axis: 2, dir: 1 }, B: { axis: 3, dir: 1 }, L: { axis: 4, dir: 1 } },
    });
    const swapped = applyBinding(
      base,
      "controller",
      "Pad 1",
      null,
      "A",
      { kind: "axis", axis: 3, dir: 1 },
      "swap",
    );
    expect(resolveProfile(swapped, "Pad 1", null).gamepadAxes).toEqual({
      A: { axis: 3, dir: 1 },
      B: { axis: 2, dir: 1 },
      L: { axis: 4, dir: 1 },
    });
  });

  it("moves an action from a stick to a button, even when a lower scope set the stick", () => {
    const base = updateScopeProfile(createEmptyProfileStore(), "global", null, null, {
      gamepadAxes: { A: { axis: 3, dir: -1 } },
    });
    const button = { kind: "button", index: 3 } as const;
    const next = applyBinding(base, "controller", "Pad 1", null, "A", button, "replace");
    const resolved = resolveProfile(next, "Pad 1", null);
    expect(resolved.gamepadButtons.A).toBe(3);
    expect(resolved.gamepadAxes?.A).toBeNull();
    expect(resolveProfile(next, null, null).gamepadAxes?.A).toEqual({ axis: 3, dir: -1 });
  });

  it("warns about the stick's D-pad default, and a swap takes the direction from it", () => {
    const base = createEmptyProfileStore();
    const up = { kind: "axis", axis: 1, dir: -1 } as const;
    expect(findConflict(base.global, "A", up)).toBe("Up");
    expect(findConflict({ ...base.global, analogToDpad: false }, "A", up)).toBeNull();

    const swapped = applyBinding(base, "global", null, null, "A", up, "swap");
    expect(swapped.global.gamepadAxes).toEqual({ A: { axis: 1, dir: -1 }, Up: null });
  });

  it("stores nothing for a D-pad direction bound to the stick that already moves it", () => {
    const base = createEmptyProfileStore();
    const up = { kind: "axis", axis: 1, dir: -1 } as const;
    expect(applyBinding(base, "global", null, null, "Up", up, "replace")).toBe(base);
  });

  it("swaps against the edited scope, not a higher-priority override", () => {
    const base = updateScopeProfile(createEmptyProfileStore(), "project", null, "proj-1", {
      keyboard: { B: "KeyC" },
    });
    const swapped = applyBinding(
      base,
      "global",
      null,
      "proj-1",
      "A",
      { kind: "key", code: "KeyZ" },
      "swap",
    );
    expect(swapped.global.keyboard.A).toBe("KeyZ");
    expect(swapped.global.keyboard.B).toBe("KeyX");
  });

  it("updates preset, deadzone, and analogToDpad per scope and resets cleanly", () => {
    const base = createEmptyProfileStore();
    const next = updateScopeProfile(base, "project", null, "proj-1", {
      preset: "xbox",
      gamepadButtons: XBOX_AB_BUTTONS,
      deadzone: 0.5,
      analogToDpad: false,
    });
    expect(resolveProfile(next, null, "proj-1").preset).toBe("xbox");
    expect(resolveProfile(next, null, "proj-1").deadzone).toBe(0.5);
    expect(resolveProfile(next, null, "proj-1").analogToDpad).toBe(false);
    expect(resolveProfile(next, null, "proj-2").preset).toBe("nintendo");

    const reset = resetScope(next, "project", null, "proj-1");
    expect(resolveProfile(reset, null, "proj-1")).toEqual(DEFAULT_GLOBAL_PROFILE);
  });

  it("formats keyboard codes cleanly for display", () => {
    expect(formatKeyCode("KeyX")).toBe("X");
    expect(formatKeyCode("ArrowUp")).toBe("Up");
    expect(formatKeyCode("Digit1")).toBe("1");
    expect(formatKeyCode("Enter")).toBe("Enter");
  });
});
