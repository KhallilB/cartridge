// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { GamepadInputSource, InputManager, KeyboardInputSource } from "./gamepad";
import { DEFAULT_GLOBAL_PROFILE, XBOX_AB_BUTTONS, createEmptyProfileStore } from "./profiles";
import { GBA_KEY_BITS, type GamepadAxisBindings } from "./types";

function mockGamepad(overrides: Partial<Gamepad> = {}): Gamepad {
  const buttons = Array.from({ length: 16 }, () => ({
    pressed: false,
    touched: false,
    value: 0,
  }));
  return {
    id: "Test Standard Pad",
    index: 0,
    connected: true,
    mapping: "standard",
    timestamp: 0,
    axes: [0, 0, 0, 0],
    buttons,
    hapticActuators: [],
    vibrationActuator: null,
    ...overrides,
  } as Gamepad;
}

function setButtons(pad: Gamepad, indices: readonly number[]): Gamepad {
  const buttons = pad.buttons.map((b, i) =>
    indices.includes(i) ? { ...b, pressed: true, value: 1 } : b,
  );
  return { ...pad, buttons } as Gamepad;
}

describe("GamepadInputSource", () => {
  it("maps standard gamepad buttons using the active Nintendo/Xbox preset", () => {
    let pads: (Gamepad | null)[] = [setButtons(mockGamepad(), [1, 9, 12])];
    const source = new GamepadInputSource({ getGamepads: () => pads });

    const nintendo = source.poll(DEFAULT_GLOBAL_PROFILE);
    expect(nintendo.mask).toBe(GBA_KEY_BITS.A | GBA_KEY_BITS.Start | GBA_KEY_BITS.Up);

    const xboxProfile = {
      ...DEFAULT_GLOBAL_PROFILE,
      preset: "xbox" as const,
      gamepadButtons: XBOX_AB_BUTTONS,
    };
    const xbox = source.poll(xboxProfile);
    expect(xbox.mask).toBe(GBA_KEY_BITS.B | GBA_KEY_BITS.Start | GBA_KEY_BITS.Up);

    pads = [null];
    expect(source.poll(DEFAULT_GLOBAL_PROFILE).mask).toBe(0);
  });

  it("enforces configurable deadzone on analog-to-D-pad axes", () => {
    const inside = mockGamepad({ axes: [0.34, -0.35, 0, 0] });
    const source = new GamepadInputSource({ getGamepads: () => [inside] });
    expect(source.poll(DEFAULT_GLOBAL_PROFILE).mask).toBe(0);

    const outside = mockGamepad({ axes: [0.36, -0.8, 0, 0] });
    const source2 = new GamepadInputSource({ getGamepads: () => [outside] });
    expect(source2.poll(DEFAULT_GLOBAL_PROFILE).mask).toBe(GBA_KEY_BITS.Right | GBA_KEY_BITS.Up);
  });

  it("presses a stick-bound action past the deadzone, without the D-pad when that is off", () => {
    const profile = {
      ...DEFAULT_GLOBAL_PROFILE,
      analogToDpad: false,
      gamepadAxes: { A: { axis: 0, dir: 1 as const }, B: { axis: 1, dir: -1 as const } },
    };
    const maskAt = (axes: number[]) =>
      new GamepadInputSource({ getGamepads: () => [mockGamepad({ axes })] }).poll(profile).mask;
    expect(maskAt([0.8, -0.8])).toBe(GBA_KEY_BITS.A | GBA_KEY_BITS.B);
    expect(maskAt([-0.8, 0.8])).toBe(0);
    expect(maskAt([0.34, -0.34])).toBe(0);
  });

  it("moves the D-pad with the stick, except in a direction another action took", () => {
    const maskAt = (y: number, gamepadAxes: GamepadAxisBindings) =>
      new GamepadInputSource({ getGamepads: () => [mockGamepad({ axes: [0, y] })] }).poll({
        ...DEFAULT_GLOBAL_PROFILE,
        gamepadAxes,
      }).mask;
    const taken = { A: { axis: 1, dir: -1 as const } };
    expect(maskAt(-0.8, taken)).toBe(GBA_KEY_BITS.A);
    expect(maskAt(0.8, taken)).toBe(GBA_KEY_BITS.Down);
    // Up once had its own stick binding, then moved to a button.
    expect(maskAt(-0.8, { Up: null })).toBe(GBA_KEY_BITS.Up);
  });

  it("immediately clears held bits when a gamepad disconnects", () => {
    let pads: (Gamepad | null)[] = [setButtons(mockGamepad(), [0, 14])];
    const source = new GamepadInputSource({ getGamepads: () => pads });
    const onDisconnect = vi.fn();
    source.onDisconnect = onDisconnect;

    // Constructing must not attach window listeners before commit-phase attach().
    window.dispatchEvent(new Event("gamepaddisconnected"));
    expect(onDisconnect).not.toHaveBeenCalled();

    source.attach();
    expect(source.poll(DEFAULT_GLOBAL_PROFILE).mask).toBe(GBA_KEY_BITS.B | GBA_KEY_BITS.Left);

    pads = [null];
    const after = source.poll(DEFAULT_GLOBAL_PROFILE);
    expect(after.mask).toBe(0);
    expect(after.hotkeys.size).toBe(0);

    window.dispatchEvent(new Event("gamepaddisconnected"));
    expect(onDisconnect).toHaveBeenCalledTimes(1);
    source.dispose();
  });

  it("reports connected gamepad id and emits workbench hotkeys", () => {
    const pad = setButtons(mockGamepad({ id: "My Controller" }), [6, 7]);
    const source = new GamepadInputSource({ getGamepads: () => [pad] });
    const profile = {
      ...DEFAULT_GLOBAL_PROFILE,
      workbenchHotkeys: { FastForward: 6, QuickSave: 7 },
    };
    const snap = source.poll(profile);
    expect(source.activeControllerId).toBe("My Controller");
    expect(snap.hotkeys.has("FastForward")).toBe(true);
    expect(snap.hotkeys.has("QuickSave")).toBe(true);
  });
});

describe("InputManager", () => {
  it("ORs keyboard and gamepad masks and fires hotkey edge transitions", () => {
    const keyboard = new KeyboardInputSource();
    let pads: (Gamepad | null)[] = [setButtons(mockGamepad({ id: "Xbox Pad" }), [0, 6])];
    const gamepad = new GamepadInputSource({ getGamepads: () => pads });
    const onHotkeyDown = vi.fn();
    const onHotkeyUp = vi.fn();

    const store = {
      ...createEmptyProfileStore(),
      global: {
        ...DEFAULT_GLOBAL_PROFILE,
        workbenchHotkeys: { FastForward: 6 },
      },
      controllers: {
        "Xbox Pad": { preset: "xbox" as const, gamepadButtons: XBOX_AB_BUTTONS },
      },
    };
    const manager = new InputManager({
      keyboard,
      gamepad,
      store,
      onHotkeyDown,
      onHotkeyUp,
    });

    keyboard.keyDown("ArrowUp");
    const first = manager.poll("p1");
    expect(first).toBe(GBA_KEY_BITS.Up | GBA_KEY_BITS.A);
    expect(onHotkeyDown).toHaveBeenCalledWith("FastForward");
    expect(onHotkeyDown).toHaveBeenCalledTimes(1);

    // Holding does not re-fire edge trigger.
    manager.poll("p1");
    expect(onHotkeyDown).toHaveBeenCalledTimes(1);

    pads = [mockGamepad()];
    const second = manager.poll("p1");
    expect(second).toBe(GBA_KEY_BITS.Up);
    expect(onHotkeyUp).toHaveBeenCalledWith("FastForward");

    keyboard.clear();
    expect(manager.poll("p1")).toBe(0);
  });
});
