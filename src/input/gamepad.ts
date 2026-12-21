import { resolveProfile } from "./profiles";
import {
  type ControlProfile,
  EMPTY_HOTKEYS,
  GBA_ACTIONS,
  GBA_KEY_BITS,
  type InputSnapshot,
  type InputSource,
  type ProfileStore,
  WORKBENCH_ACTIONS,
  type WorkbenchAction,
} from "./types";

export interface GamepadProvider {
  getGamepads(): readonly (Gamepad | null)[];
}

export class KeyboardInputSource implements InputSource {
  private readonly heldCodes = new Set<string>();

  keyDown(code: string): void {
    this.heldCodes.add(code);
  }

  keyUp(code: string): void {
    this.heldCodes.delete(code);
  }

  clear(): void {
    this.heldCodes.clear();
  }

  poll(profile: ControlProfile): InputSnapshot {
    let mask = 0;
    for (const action of GBA_ACTIONS) {
      if (this.heldCodes.has(profile.keyboard[action])) mask |= GBA_KEY_BITS[action];
    }
    return { mask, hotkeys: EMPTY_HOTKEYS };
  }
}

const defaultGamepadProvider = (): GamepadProvider => ({
  getGamepads: () => (typeof navigator.getGamepads === "function" ? navigator.getGamepads() : []),
});

export class GamepadInputSource implements InputSource {
  private readonly provider: GamepadProvider;
  private readonly onConnected = () => {};
  private readonly onDisconnected = () => {
    this.activeControllerId = null;
    this.onDisconnect?.();
  };

  private attached = false;
  activeControllerId: string | null = null;
  onDisconnect?: () => void;

  constructor(provider: GamepadProvider = defaultGamepadProvider()) {
    this.provider = provider;
  }

  attach(): void {
    if (this.attached || typeof window === "undefined") return;
    this.attached = true;
    window.addEventListener("gamepadconnected", this.onConnected);
    window.addEventListener("gamepaddisconnected", this.onDisconnected);
  }

  dispose(): void {
    if (!this.attached || typeof window === "undefined") return;
    this.attached = false;
    window.removeEventListener("gamepadconnected", this.onConnected);
    window.removeEventListener("gamepaddisconnected", this.onDisconnected);
  }

  currentControllerId(): string | null {
    const id = this.firstConnectedPad()?.id ?? null;
    this.activeControllerId = id;
    return id;
  }

  currentGamepad(): Gamepad | null {
    const pad = this.firstConnectedPad();
    this.activeControllerId = pad?.id ?? null;
    return pad;
  }

  poll(profile: ControlProfile): InputSnapshot {
    const pad = this.firstConnectedPad();
    if (!pad) {
      // Clear active id immediately so disconnected controllers never leave stuck bits.
      this.activeControllerId = null;
      return { mask: 0, hotkeys: EMPTY_HOTKEYS };
    }
    this.activeControllerId = pad.id;

    let mask = 0;
    for (const action of GBA_ACTIONS) {
      if (pad.buttons[profile.gamepadButtons[action]]?.pressed === true) {
        mask |= GBA_KEY_BITS[action];
      }
      const axis = profile.gamepadAxes?.[action];
      if (axis) {
        const value = pad.axes[axis.axis] ?? 0;
        if (axis.dir < 0 ? value < -profile.deadzone : value > profile.deadzone) {
          mask |= GBA_KEY_BITS[action];
        }
      }
    }

    if (profile.analogToDpad !== false) {
      const x = pad.axes[0] ?? 0;
      const y = pad.axes[1] ?? 0;
      if (x < -profile.deadzone) mask |= GBA_KEY_BITS.Left;
      else if (x > profile.deadzone) mask |= GBA_KEY_BITS.Right;
      if (y < -profile.deadzone) mask |= GBA_KEY_BITS.Up;
      else if (y > profile.deadzone) mask |= GBA_KEY_BITS.Down;
    }

    const hotkeys = new Set<WorkbenchAction>();
    for (const action of WORKBENCH_ACTIONS) {
      const idx = profile.workbenchHotkeys[action];
      if (idx !== undefined && pad.buttons[idx]?.pressed === true) hotkeys.add(action);
    }

    return { mask, hotkeys };
  }

  private firstConnectedPad(): Gamepad | null {
    for (const pad of this.provider.getGamepads()) {
      if (pad?.connected) return pad;
    }
    return null;
  }
}

export interface InputManagerOptions {
  readonly keyboard: KeyboardInputSource;
  readonly gamepad: GamepadInputSource;
  readonly store: ProfileStore;
  readonly onHotkeyDown?: (action: WorkbenchAction) => void;
  readonly onHotkeyUp?: (action: WorkbenchAction) => void;
}

export class InputManager {
  readonly keyboard: KeyboardInputSource;
  readonly gamepad: GamepadInputSource;
  store: ProfileStore;
  onHotkeyDown?: (action: WorkbenchAction) => void;
  onHotkeyUp?: (action: WorkbenchAction) => void;

  private readonly activeHotkeys = new Set<WorkbenchAction>();

  constructor(options: InputManagerOptions) {
    this.keyboard = options.keyboard;
    this.gamepad = options.gamepad;
    this.store = options.store;
    this.onHotkeyDown = options.onHotkeyDown;
    this.onHotkeyUp = options.onHotkeyUp;
  }

  isBoundKey(projectId: string | null, code: string): boolean {
    const profile = resolveProfile(this.store, this.gamepad.currentControllerId(), projectId);
    return GBA_ACTIONS.some((action) => profile.keyboard[action] === code);
  }

  peekMask(projectId: string | null): number {
    const profile = resolveProfile(this.store, this.gamepad.currentControllerId(), projectId);
    return this.keyboard.poll(profile).mask | this.gamepad.poll(profile).mask;
  }

  poll(projectId: string | null): number {
    const controllerId = this.gamepad.currentControllerId();
    const profile = resolveProfile(this.store, controllerId, projectId);
    const kb = this.keyboard.poll(profile);
    const gp = this.gamepad.poll(profile);

    for (const action of gp.hotkeys) {
      if (!this.activeHotkeys.has(action)) {
        this.activeHotkeys.add(action);
        this.onHotkeyDown?.(action);
      }
    }
    for (const action of this.activeHotkeys) {
      if (!gp.hotkeys.has(action)) {
        this.activeHotkeys.delete(action);
        this.onHotkeyUp?.(action);
      }
    }

    return kb.mask | gp.mask;
  }

  releaseHotkeys(): void {
    for (const action of this.activeHotkeys) {
      this.activeHotkeys.delete(action);
      this.onHotkeyUp?.(action);
    }
  }

  dispose(): void {
    this.releaseHotkeys();
    this.gamepad.dispose();
  }
}
