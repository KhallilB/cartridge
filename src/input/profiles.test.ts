import { describe, expect, it } from "vitest";
import {
  DEFAULT_DEADZONE,
  DEFAULT_GLOBAL_PROFILE,
  NINTENDO_AB_BUTTONS,
  PROFILES_STORAGE_KEY,
  XBOX_AB_BUTTONS,
  createEmptyProfileStore,
  loadProfileStore,
  parseProfileStore,
  resolveProfile,
  saveProfileStore,
} from "./profiles";

describe("input profiles", () => {
  it("exposes Nintendo and Xbox A/B presets with default deadzone 0.35", () => {
    expect(DEFAULT_DEADZONE).toBe(0.35);
    expect(DEFAULT_GLOBAL_PROFILE.deadzone).toBe(0.35);
    expect(NINTENDO_AB_BUTTONS.A).toBe(1);
    expect(NINTENDO_AB_BUTTONS.B).toBe(0);
    expect(XBOX_AB_BUTTONS.A).toBe(0);
    expect(XBOX_AB_BUTTONS.B).toBe(1);
    expect(DEFAULT_GLOBAL_PROFILE.gamepadButtons.A).toBe(NINTENDO_AB_BUTTONS.A);
  });

  it("merges global -> per-controller -> per-project overrides in order", () => {
    const store = {
      version: 1 as const,
      global: { ...DEFAULT_GLOBAL_PROFILE, deadzone: 0.4 },
      controllers: {
        "Xbox Wireless Controller": {
          preset: "xbox" as const,
          gamepadButtons: XBOX_AB_BUTTONS,
          deadzone: 0.25,
          workbenchHotkeys: { QuickSave: 6 },
        },
      },
      projects: {
        "proj-1": {
          gamepadButtons: { A: 2 },
          workbenchHotkeys: { ReloadLatest: 7 },
        },
      },
    };

    const resolved = resolveProfile(store, "Xbox Wireless Controller", "proj-1");
    expect(resolved.deadzone).toBe(0.25);
    expect(resolved.preset).toBe("xbox");
    expect(resolved.gamepadButtons.A).toBe(2);
    expect(resolved.gamepadButtons.B).toBe(1);
    expect(resolved.gamepadButtons.Start).toBe(9);
    expect(resolved.workbenchHotkeys.QuickSave).toBe(6);
    expect(resolved.workbenchHotkeys.ReloadLatest).toBe(7);

    const otherProject = resolveProfile(store, "Xbox Wireless Controller", "proj-2");
    expect(otherProject.gamepadButtons.A).toBe(0);
    expect(otherProject.workbenchHotkeys.ReloadLatest).toBeUndefined();

    const unknownController = resolveProfile(store, "Unknown Pad", null);
    expect(unknownController.deadzone).toBe(0.4);
    expect(unknownController.gamepadButtons.A).toBe(NINTENDO_AB_BUTTONS.A);
  });

  it("fails closed to validated defaults on corrupted or unknown JSON", () => {
    const cases = [
      "{not json",
      "null",
      "[]",
      JSON.stringify({ version: 99, global: {} }),
      JSON.stringify({ version: 1, global: { deadzone: 1.5 } }),
      JSON.stringify({ version: 1, global: { deadzone: "bad" } }),
      JSON.stringify({ version: 1, global: { preset: "playstation" } }),
      JSON.stringify({ version: 1, global: { keyboard: { A: 123 } } }),
      JSON.stringify({ version: 1, global: { gamepadButtons: { A: -1 } } }),
      JSON.stringify({ version: 1, global: { analogToDpad: "no" } }),
      JSON.stringify({ version: 1, global: { gamepadAxes: { A: { axis: 0, dir: 0 } } } }),
      JSON.stringify({ version: 1, controllers: { bad: "shape" } }),
      JSON.stringify({ version: 1, projects: { bad: { deadzone: Number.NaN } } }),
    ];

    for (const raw of cases) {
      const parsed = parseProfileStore(raw);
      expect(parsed.ok).toBe(false);
    }

    const storage = {
      getItem: () => "{corrupted",
      setItem: () => {},
    };
    expect(loadProfileStore(storage)).toEqual(createEmptyProfileStore());
  });

  it("persists and reloads a valid profile store", () => {
    const data = new Map<string, string>();
    const storage = {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => {
        data.set(k, v);
      },
    };
    const store = {
      ...createEmptyProfileStore(),
      controllers: {
        "Pad 1": {
          preset: "xbox" as const,
          gamepadButtons: XBOX_AB_BUTTONS,
          deadzone: 0.3,
          analogToDpad: false,
          gamepadAxes: { A: { axis: 2, dir: -1 as const }, B: null },
        },
      },
    };
    saveProfileStore(store, storage);
    expect(data.has(PROFILES_STORAGE_KEY)).toBe(true);
    expect(loadProfileStore(storage)).toEqual(store);
  });

  it("never throws when storage access fails", () => {
    const broken = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("quota");
      },
    };
    expect(loadProfileStore(broken)).toEqual(createEmptyProfileStore());
    expect(() => saveProfileStore(createEmptyProfileStore(), broken)).not.toThrow();
  });
});
