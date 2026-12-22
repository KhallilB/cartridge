import { DEFAULT_GLOBAL_PROFILE, resolveProfile, stickBinding } from "./profiles";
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

export function findConflict(
  profile: ReturnType<typeof resolveProfile>,
  target: GbaAction,
  input: CapturedInput,
): GbaAction | null {
  for (const action of GBA_ACTIONS) {
    if (action === target) continue;
    if (input.kind === "key" && profile.keyboard[action] === input.code) return action;
    if (input.kind === "button" && profile.gamepadButtons[action] === input.index) return action;
    if (input.kind === "axis") {
      const bound = stickBinding(profile, action);
      if (bound && bound.axis === input.axis && bound.dir === input.dir) return action;
    }
  }
  return null;
}

export function updateScopeProfile(
  store: ProfileStore,
  scope: ProfileScope,
  controllerId: string | null,
  projectId: string | null,
  patch: ProfileOverride,
): ProfileStore {
  if (scope === "global") {
    return {
      ...store,
      global: {
        ...store.global,
        ...patch,
        keyboard: patch.keyboard
          ? { ...store.global.keyboard, ...patch.keyboard }
          : store.global.keyboard,
        gamepadButtons: patch.gamepadButtons
          ? { ...store.global.gamepadButtons, ...patch.gamepadButtons }
          : store.global.gamepadButtons,
        ...(patch.gamepadAxes || store.global.gamepadAxes
          ? { gamepadAxes: { ...store.global.gamepadAxes, ...patch.gamepadAxes } }
          : {}),
      },
    };
  }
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
  const conflict = findConflict(active, target, input);
  if (input.kind === "key") {
    const keyboard: Partial<Record<GbaAction, string>> = { [target]: input.code };
    if (mode === "swap" && conflict) keyboard[conflict] = active.keyboard[target];
    return updateScopeProfile(store, scope, controllerId, projectId, { keyboard });
  }
  if (input.kind === "button") {
    const gamepadButtons: Partial<Record<GbaAction, number>> = { [target]: input.index };
    if (mode === "swap" && conflict) gamepadButtons[conflict] = active.gamepadButtons[target];
    return updateScopeProfile(store, scope, controllerId, projectId, {
      gamepadButtons,
      ...(active.gamepadAxes?.[target] ? { gamepadAxes: { [target]: null } } : {}),
    });
  }
  const current = stickBinding(active, target);
  if (current?.axis === input.axis && current.dir === input.dir) return store;
  const gamepadAxes: Partial<Record<GbaAction, AxisBinding | null>> = {
    [target]: { axis: input.axis, dir: input.dir },
  };
  if (mode === "swap" && conflict) gamepadAxes[conflict] = current;
  return updateScopeProfile(store, scope, controllerId, projectId, { gamepadAxes });
}

export function formatKeyCode(code: string): string {
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  if (code.startsWith("Arrow")) return code.slice(5);
  return code;
}

export function formatAxisBinding(axis: AxisBinding): string {
  return `Axis ${axis.axis} ${axis.dir < 0 ? "−" : "+"}`;
}
