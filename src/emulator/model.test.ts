import { describe, expect, it } from "vitest";
import {
  type EmulatorStatus,
  describeStateError,
  isRunningHead,
  keyBit,
  parseEmulatorStatus,
} from "./model";

const RAW = {
  project_id: "p1",
  loaded_rev: 2,
  loaded_artifact_sha256: "aa",
  core_version: "mgba",
  frame: 7,
  paused: false,
  speed: 2,
  keys: 0,
};

const RUNNING: EmulatorStatus = {
  projectId: "p1",
  rev: 2,
  artifactSha256: "aa",
  frame: 7,
  paused: false,
  speed: 2,
};

describe("emulator model", () => {
  it("parses a loaded status and rejects one it cannot trust", () => {
    expect(parseEmulatorStatus(RAW)).toEqual({ ok: true, value: RUNNING });
    expect(parseEmulatorStatus({ ...RAW, project_id: null })).toEqual({ ok: true, value: null });
    for (const bad of [null, { ...RAW, loaded_rev: "2" }, { ...RAW, speed: 0 }]) {
      expect(parseEmulatorStatus(bad).ok).toBe(false);
    }
  });

  it.each([
    ["the same bytes", { projectId: "p1", rev: 2, sha256: "aa" }, true],
    ["a newer revision", { projectId: "p1", rev: 3, sha256: "bb" }, false],
    // An undo commits a new revision whose bytes match the running build.
    ["a newer revision with identical bytes", { projectId: "p1", rev: 4, sha256: "aa" }, true],
    // The store can still be catching up with the commit that was just loaded.
    ["a head older than the running build", { projectId: "p1", rev: 1, sha256: "bb" }, true],
    ["another project with the same bytes", { projectId: "p2", rev: 2, sha256: "aa" }, false],
  ])("compares the running build with %s", (_label, head, current) => {
    expect(isRunningHead(RUNNING, head)).toBe(current);
  });

  it("maps physical keys to the emu_input bit mask", () => {
    const bits = Object.fromEntries(
      [
        "KeyX",
        "KeyZ",
        "Backspace",
        "Enter",
        "ArrowRight",
        "ArrowLeft",
        "ArrowUp",
        "ArrowDown",
        "KeyS",
        "KeyA",
        "Tab",
      ].map((code) => [code, keyBit(code)]),
    );
    expect(bits).toEqual({
      KeyX: 1,
      KeyZ: 2,
      Backspace: 4,
      Enter: 8,
      ArrowRight: 16,
      ArrowLeft: 32,
      ArrowUp: 64,
      ArrowDown: 128,
      KeyS: 256,
      KeyA: 512,
      Tab: 0,
    });
  });

  it("explains save-state failures by slot without the raw hashes", () => {
    const raw = "save state needs ROM aa on mgba, but ROM bb on mgba is loaded";
    const incompatible = describeStateError({ code: "STATE_INCOMPATIBLE", message: raw }, 3);
    expect(incompatible).toContain("Slot 3");
    expect(incompatible).not.toContain("ROM aa");
    expect(describeStateError({ code: "NOT_FOUND", message: "x" }, 3)).toContain("Slot 3");
    expect(describeStateError({ code: "EMULATOR_FAILED", message: "core died" }, 3)).toBe(
      "core died",
    );
  });
});
