import { DEFAULT_GLOBAL_PROFILE, mergeOverride, resolveProfile, stickBinding } from "./profiles";
import {
  type AxisBinding,
  type CapturedInput,
  type ControlProfile,
  GBA_ACTIONS,
  type GbaAction,
  type ProfileOverride,
  type ProfileScope,
  type ProfileStore,
} from "./types";

export const AXIS_CAPTURE_THRESHOLD = 0.6;
export const WIZARD_SEQUENCE: readonly GbaAction[] = [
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
];

export function detectGamepadCapture(pad: Gamepad | null): CapturedInput | null {
  if (!pad?.connected) return null;
  for (let i = 0; i < pad.buttons.length; i += 1) {
    if (pad.buttons[i]?.pressed) return { kind: "button", index: i };
  }
  for (let i = 0; i < pad.axes.length; i += 1) {
    const value = pad.axes[i] ?? 0;
    if (Math.abs(value) > AXIS_CAPTURE_THRESHOLD) {
      return { kind: "axis", axis: i, dir: value < 0 ? -1 : 1 };
    }
  }
  return null;
}

/** Shortcuts are not the player's, and a key with no code can't be saved. */
export const isBindableKey = (e: KeyboardEvent) =>
  e.code !== "" && !e.metaKey && !e.ctrlKey && !e.altKey;

function findConflicts(
  profile: ControlProfile,
  target: GbaAction,
  input: CapturedInput,
): readonly GbaAction[] {
  return GBA_ACTIONS.filter((action) => {
    if (action === target) return false;
    if (input.kind === "key") return profile.keyboard[action] === input.code;
    if (input.kind === "button") return profile.gamepadButtons[action] === input.index;
    const bound = stickBinding(profile, action);
    return bound?.axis === input.axis && bound.dir === input.dir;
  });
}

export function findConflict(
  profile: ControlProfile,
  target: GbaAction,
  input: CapturedInput,
): GbaAction | null {
  return findConflicts(profile, target, input)[0] ?? null;
}

export function updateScopeProfile(
  store: ProfileStore,
  scope: ProfileScope,
  controllerId: string | null,
  projectId: string | null,
  patch: ProfileOverride,
): ProfileStore {
  if (scope === "global") return { ...store, global: mergeOverride(store.global, patch) };
  if (scope === "controller" && controllerId) {
    const prev = store.controllers[controllerId] ?? {};
    return {
      ...store,
      controllers: {
        ...store.controllers,
        [controllerId]: mergePatch(prev, patch),
      },
    };
  }
  if (scope === "project" && projectId) {
    const prev = store.projects[projectId] ?? {};
    return {
      ...store,
      projects: {
        ...store.projects,
        [projectId]: mergePatch(prev, patch),
      },
    };
  }
  return store;
}

function mergePatch(prev: ProfileOverride, patch: ProfileOverride): ProfileOverride {
  return {
    ...prev,
    ...patch,
    ...(patch.keyboard || prev.keyboard
      ? { keyboard: { ...prev.keyboard, ...patch.keyboard } }
      : {}),
    ...(patch.gamepadButtons || prev.gamepadButtons
      ? { gamepadButtons: { ...prev.gamepadButtons, ...patch.gamepadButtons } }
      : {}),
    ...(patch.gamepadAxes || prev.gamepadAxes
      ? { gamepadAxes: { ...prev.gamepadAxes, ...patch.gamepadAxes } }
      : {}),
  };
}

export function resetScope(
  store: ProfileStore,
  scope: ProfileScope,
  controllerId: string | null,
  projectId: string | null,
): ProfileStore {
  if (scope === "global") return { ...store, global: DEFAULT_GLOBAL_PROFILE };
  if (scope === "controller" && controllerId) {
    const { [controllerId]: _, ...rest } = store.controllers;
    return { ...store, controllers: rest };
  }
  if (scope === "project" && projectId) {
    const { [projectId]: _, ...rest } = store.projects;
    return { ...store, projects: rest };
  }
  return store;
}

/** The profile an edit in `scope` works on, without the overrides ranked above it. */
export function resolveScopeProfile(
  store: ProfileStore,
  scope: ProfileScope,
  controllerId: string | null,
  projectId: string | null,
): ControlProfile {
  return resolveProfile(
    store,
    scope === "global" ? null : controllerId,
    scope === "project" ? projectId : null,
  );
}

function rebind<T>(
  target: GbaAction,
  value: T,
  displaced: readonly GbaAction[],
  handedOver: T | null,
): Partial<Record<GbaAction, T | null>> {
  const patch: Partial<Record<GbaAction, T | null>> = { [target]: value };
  for (const action of displaced) patch[action] = handedOver;
  return patch;
}

/** Swap hands the target's old input to the first conflict; replace unbinds every conflict. */
export function applyBinding(
  store: ProfileStore,
  scope: ProfileScope,
  controllerId: string | null,
  projectId: string | null,
  target: GbaAction,
  input: CapturedInput,
  mode: "replace" | "swap",
): ProfileStore {
  const active = resolveScopeProfile(store, scope, controllerId, projectId);
  const swap = mode === "swap";
  const conflicts = findConflicts(active, target, input);
  const displaced = swap ? conflicts.slice(0, 1) : conflicts;
  if (input.kind === "key") {
    const old = swap ? active.keyboard[target] : null;
    const keyboard = rebind(target, input.code, displaced, old);
    return updateScopeProfile(store, scope, controllerId, projectId, { keyboard });
  }
  if (input.kind === "button") {
    const old = swap ? active.gamepadButtons[target] : null;
    const gamepadButtons = rebind(target, input.index, displaced, old);
    return updateScopeProfile(store, scope, controllerId, projectId, {
      gamepadButtons,
      ...(active.gamepadAxes?.[target] ? { gamepadAxes: { [target]: null } } : {}),
    });
  }
  const current = stickBinding(active, target);
  const unchanged = current?.axis === input.axis && current.dir === input.dir;
  if (unchanged && (swap || displaced.length === 0)) return store;
  const stick: AxisBinding = { axis: input.axis, dir: input.dir };
  const gamepadAxes = rebind(target, stick, displaced, swap ? current : null);
  return updateScopeProfile(store, scope, controllerId, projectId, { gamepadAxes });
}

const UNBOUND_LABEL = "Unbound";

export function formatKeyCode(code: string | null): string {
  if (code === null) return UNBOUND_LABEL;
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  if (code.startsWith("Arrow")) return code.slice(5);
  return code;
}

export function formatAxisBinding(axis: AxisBinding): string {
  return `Axis ${axis.axis} ${axis.dir < 0 ? "−" : "+"}`;
}

/** Without a button of its own, a D-pad action may still be moved by the stick. */
export function formatPadBinding(profile: ControlProfile, action: GbaAction): string {
  const button = profile.gamepadButtons[action];
  const axis =
    profile.gamepadAxes?.[action] ?? (button === null ? stickBinding(profile, action) : null);
  if (axis) return formatAxisBinding(axis);
  return button === null ? UNBOUND_LABEL : `Btn ${button}`;
}
