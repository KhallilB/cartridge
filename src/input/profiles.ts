import type { ParseResult } from "../ipc/types";
import {
  type AxisBinding,
  type ControlProfile,
  GBA_ACTIONS,
  type GamepadAxisBindings,
  type GamepadButtonBindings,
  type GbaAction,
  type InputPreset,
  type KeyboardBindings,
  type ProfileOverride,
  type ProfileStore,
  WORKBENCH_ACTIONS,
} from "./types";

export const PROFILES_STORAGE_KEY = "cartridge.input.profiles.v1";
export const DEFAULT_DEADZONE = 0.35;

export const DEFAULT_KEYBOARD_BINDINGS: KeyboardBindings = {
  A: "KeyX",
  B: "KeyZ",
  Select: "Backspace",
  Start: "Enter",
  Right: "ArrowRight",
  Left: "ArrowLeft",
  Up: "ArrowUp",
  Down: "ArrowDown",
  R: "KeyS",
  L: "KeyA",
};

// W3C Standard Mapping: button 1 is right face (Nintendo A), button 0 is bottom face (Nintendo B).
export const NINTENDO_AB_BUTTONS: GamepadButtonBindings = {
  A: 1,
  B: 0,
  Select: 8,
  Start: 9,
  Right: 15,
  Left: 14,
  Up: 12,
  Down: 13,
  R: 5,
  L: 4,
};

export const XBOX_AB_BUTTONS: GamepadButtonBindings = {
  ...NINTENDO_AB_BUTTONS,
  A: 0,
  B: 1,
};

export const DEFAULT_GLOBAL_PROFILE: ControlProfile = {
  preset: "nintendo",
  deadzone: DEFAULT_DEADZONE,
  keyboard: DEFAULT_KEYBOARD_BINDINGS,
  gamepadButtons: NINTENDO_AB_BUTTONS,
  workbenchHotkeys: {},
};

export const createEmptyProfileStore = (): ProfileStore => ({
  version: 1,
  global: DEFAULT_GLOBAL_PROFILE,
  controllers: {},
  projects: {},
});

export function resolveProfile(
  store: ProfileStore,
  controllerId: string | null,
  projectId: string | null,
): ControlProfile {
  const controller = controllerId ? store.controllers[controllerId] : undefined;
  const project = projectId ? store.projects[projectId] : undefined;
  return mergeOverride(mergeOverride(store.global, controller), project);
}

const STICK_DPAD: GamepadAxisBindings = {
  Left: { axis: 0, dir: -1 },
  Right: { axis: 0, dir: 1 },
  Up: { axis: 1, dir: -1 },
  Down: { axis: 1, dir: 1 },
};

/** The stick direction that presses `action`: its own, else the D-pad default if still free. */
export function stickBinding(profile: ControlProfile, action: GbaAction): AxisBinding | null {
  const own = profile.gamepadAxes?.[action];
  const spare = profile.analogToDpad === false ? null : STICK_DPAD[action];
  if (own || !spare) return own ?? null;
  const taken = Object.values(profile.gamepadAxes ?? {}).some(
    (axis) => axis?.axis === spare.axis && axis.dir === spare.dir,
  );
  return taken ? null : spare;
}

export function mergeOverride(base: ControlProfile, override?: ProfileOverride): ControlProfile {
  if (!override) return base;
  return {
    preset: override.preset ?? base.preset,
    deadzone: override.deadzone ?? base.deadzone,
    ...(override.analogToDpad !== undefined || base.analogToDpad !== undefined
      ? { analogToDpad: override.analogToDpad ?? base.analogToDpad }
      : {}),
    keyboard: override.keyboard ? { ...base.keyboard, ...override.keyboard } : base.keyboard,
    gamepadButtons: override.gamepadButtons
      ? { ...base.gamepadButtons, ...override.gamepadButtons }
      : base.gamepadButtons,
    ...(override.gamepadAxes || base.gamepadAxes
      ? { gamepadAxes: { ...base.gamepadAxes, ...override.gamepadAxes } }
      : {}),
    workbenchHotkeys: override.workbenchHotkeys
      ? { ...base.workbenchHotkeys, ...override.workbenchHotkeys }
      : base.workbenchHotkeys,
  };
}

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isPreset = (v: unknown): v is InputPreset => v === "nintendo" || v === "xbox";
const isDeadzone = (v: unknown): v is number =>
  typeof v === "number" && Number.isFinite(v) && v >= 0 && v < 1;
const isButtonIndex = (v: unknown): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
const isKeyCode = (v: unknown): v is string => typeof v === "string" && v.length > 0;
const orUnbound =
  <T>(guard: (v: unknown) => v is T) =>
  (v: unknown): v is T | null =>
    v === null || guard(v);
const isAxisBinding = (v: unknown): v is AxisBinding =>
  isRecord(v) && isButtonIndex(v.axis) && (v.dir === -1 || v.dir === 1);

function parseActionMap<K extends string, V>(
  raw: unknown,
  keys: readonly K[],
  guard: (v: unknown) => v is V,
  label: string,
): ParseResult<Partial<Record<K, V>>> {
  if (!isRecord(raw)) return { ok: false, error: `invalid ${label}` };
  const out: Partial<Record<K, V>> = {};
  for (const key of keys) {
    if (!(key in raw)) continue;
    const val = raw[key];
    if (!guard(val)) return { ok: false, error: `invalid ${label} for ${key}` };
    out[key] = val;
  }
  return { ok: true, value: out };
}

function parseOverride(raw: unknown): ParseResult<ProfileOverride> {
  if (!isRecord(raw)) return { ok: false, error: "invalid profile override" };
  const out: { -readonly [K in keyof ProfileOverride]: ProfileOverride[K] } = {};
  if ("preset" in raw) {
    if (!isPreset(raw.preset)) return { ok: false, error: "invalid preset" };
    out.preset = raw.preset;
  }
  if ("deadzone" in raw) {
    if (!isDeadzone(raw.deadzone)) return { ok: false, error: "invalid deadzone" };
    out.deadzone = raw.deadzone;
  }
  if ("analogToDpad" in raw) {
    if (typeof raw.analogToDpad !== "boolean") {
      return { ok: false, error: "invalid analogToDpad" };
    }
    out.analogToDpad = raw.analogToDpad;
  }
  if ("keyboard" in raw) {
    const parsed = parseActionMap(
      raw.keyboard,
      GBA_ACTIONS,
      orUnbound(isKeyCode),
      "keyboard binding",
    );
    if (!parsed.ok) return parsed;
    out.keyboard = parsed.value;
  }
  if ("gamepadButtons" in raw) {
    const parsed = parseActionMap(
      raw.gamepadButtons,
      GBA_ACTIONS,
      orUnbound(isButtonIndex),
      "button index",
    );
    if (!parsed.ok) return parsed;
    out.gamepadButtons = parsed.value;
  }
  if ("gamepadAxes" in raw) {
    const parsed = parseActionMap(
      raw.gamepadAxes,
      GBA_ACTIONS,
      orUnbound(isAxisBinding),
      "axis binding",
    );
    if (!parsed.ok) return parsed;
    out.gamepadAxes = parsed.value;
  }
  if ("workbenchHotkeys" in raw) {
    const parsed = parseActionMap(
      raw.workbenchHotkeys,
      WORKBENCH_ACTIONS,
      isButtonIndex,
      "hotkey index",
    );
    if (!parsed.ok) return parsed;
    out.workbenchHotkeys = parsed.value;
  }
  return { ok: true, value: out };
}

function parseOverrideMap(raw: unknown): ParseResult<Readonly<Record<string, ProfileOverride>>> {
  if (!isRecord(raw)) return { ok: false, error: "invalid override map" };
  const out: Record<string, ProfileOverride> = {};
  for (const [id, entry] of Object.entries(raw)) {
    const parsed = parseOverride(entry);
    if (!parsed.ok) return parsed;
    out[id] = parsed.value;
  }
  return { ok: true, value: out };
}

export function parseProfileStore(rawJson: string): ParseResult<ProfileStore> {
  let raw: unknown;
  try {
    raw = JSON.parse(rawJson);
  } catch {
    return { ok: false, error: "corrupted profile JSON" };
  }
  if (!isRecord(raw) || raw.version !== 1) {
    return { ok: false, error: "unsupported profile version" };
  }
  const global =
    raw.global === undefined ? { ok: true as const, value: {} } : parseOverride(raw.global);
  if (!global.ok) return global;
  const controllers =
    raw.controllers === undefined
      ? { ok: true as const, value: {} }
      : parseOverrideMap(raw.controllers);
  if (!controllers.ok) return controllers;
  const projects =
    raw.projects === undefined ? { ok: true as const, value: {} } : parseOverrideMap(raw.projects);
  if (!projects.ok) return projects;

  return {
    ok: true,
    value: {
      version: 1,
      global: mergeOverride(DEFAULT_GLOBAL_PROFILE, global.value),
      controllers: controllers.value,
      projects: projects.value,
    },
  };
}

export interface ProfileStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const defaultStorage = (): ProfileStorage | null => {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
};

export function loadProfileStore(storage: ProfileStorage | null = defaultStorage()): ProfileStore {
  if (!storage) return createEmptyProfileStore();
  try {
    const raw = storage.getItem(PROFILES_STORAGE_KEY);
    if (!raw) return createEmptyProfileStore();
    const parsed = parseProfileStore(raw);
    return parsed.ok ? parsed.value : createEmptyProfileStore();
  } catch {
    return createEmptyProfileStore();
  }
}

export function saveProfileStore(
  store: ProfileStore,
  storage: ProfileStorage | null = defaultStorage(),
): void {
  if (!storage) return;
  try {
    storage.setItem(PROFILES_STORAGE_KEY, JSON.stringify(store));
  } catch {
    // Storage quota or privacy mode errors must not break emulator input.
  }
}
