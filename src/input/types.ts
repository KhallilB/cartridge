// Active-high GBA KEYINPUT bit positions matching src-tauri/src/emulator/core.rs.
export const GBA_KEY_BITS = {
  A: 1 << 0,
  B: 1 << 1,
  Select: 1 << 2,
  Start: 1 << 3,
  Right: 1 << 4,
  Left: 1 << 5,
  Up: 1 << 6,
  Down: 1 << 7,
  R: 1 << 8,
  L: 1 << 9,
} as const;

export type GbaAction = keyof typeof GBA_KEY_BITS;

export const GBA_ACTIONS: readonly GbaAction[] = [
  "A",
  "B",
  "Select",
  "Start",
  "Right",
  "Left",
  "Up",
  "Down",
  "R",
  "L",
];

export type WorkbenchAction = "FastForward" | "Pause" | "ReloadLatest" | "QuickSave" | "QuickLoad";

export const WORKBENCH_ACTIONS: readonly WorkbenchAction[] = [
  "FastForward",
  "Pause",
  "ReloadLatest",
  "QuickSave",
  "QuickLoad",
];

export type InputPreset = "nintendo" | "xbox";
export type ProfileScope = "global" | "controller" | "project";

export interface AxisBinding {
  readonly axis: number;
  readonly dir: -1 | 1;
}

export type CapturedInput =
  | { readonly kind: "key"; readonly code: string }
  | { readonly kind: "button"; readonly index: number }
  | { readonly kind: "axis"; readonly axis: number; readonly dir: -1 | 1 };

/** Null leaves the action unbound, hiding any binding from a lower scope. */
export type KeyboardBindings = Readonly<Record<GbaAction, string | null>>;
export type GamepadButtonBindings = Readonly<Record<GbaAction, number | null>>;
/** Null cancels a stick binding made in a lower scope. */
export type GamepadAxisBindings = Readonly<Partial<Record<GbaAction, AxisBinding | null>>>;
export type WorkbenchHotkeyBindings = Readonly<Partial<Record<WorkbenchAction, number>>>;

export interface ControlProfile {
  readonly preset: InputPreset;
  readonly deadzone: number;
  readonly analogToDpad?: boolean;
  readonly keyboard: KeyboardBindings;
  readonly gamepadButtons: GamepadButtonBindings;
  readonly gamepadAxes?: GamepadAxisBindings;
  readonly workbenchHotkeys: WorkbenchHotkeyBindings;
}

export interface ProfileOverride {
  readonly preset?: InputPreset;
  readonly deadzone?: number;
  readonly analogToDpad?: boolean;
  readonly keyboard?: Partial<KeyboardBindings>;
  readonly gamepadButtons?: Partial<GamepadButtonBindings>;
  readonly gamepadAxes?: GamepadAxisBindings;
  readonly workbenchHotkeys?: WorkbenchHotkeyBindings;
}

export interface ProfileStore {
  readonly version: 1;
  readonly global: ControlProfile;
  readonly controllers: Readonly<Record<string, ProfileOverride>>;
  readonly projects: Readonly<Record<string, ProfileOverride>>;
}

export interface InputSnapshot {
  readonly mask: number;
  readonly hotkeys: ReadonlySet<WorkbenchAction>;
}

export interface InputSource {
  poll(profile: ControlProfile): InputSnapshot;
}

export const EMPTY_HOTKEYS: ReadonlySet<WorkbenchAction> = new Set();
