import { describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { commitEdit, restoreRevision, whyNotSaved } from "./versionActions";

const diskFull = { code: "INTERNAL", message: "disk is full" };

function setup(answers: { commit?: object; reject?: object } = {}) {
  const calls: [string, unknown][] = [];
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    calls.push([name, params.proposal_id]);
    if (name === "changes_revert_propose") return { id: "staged-1" };
    const failure = name === "changes_commit" ? answers.commit : answers.reject;
    if (failure) throw failure;
    return { rev: 7 };
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  return { client, calls, restore: () => restoreRevision(client, "p", 2, 4) };
}

describe("whyNotSaved", () => {
  it("tells a person what to do when the version moved on, and passes on any other reason", () => {
    const forAgents = "Expected version 7, but the current version is 8. Read the project again";
    expect(whyNotSaved({ code: "REVISION_CONFLICT", message: forAgents })).toBe(
      "The game changed in the meantime. Look at the latest version, then try again.",
    );
    expect(whyNotSaved(diskFull)).toBe("disk is full");
  });
});

describe("commitEdit", () => {
  it("saves nothing and says so when the answer names no edit", async () => {
    const { client, calls } = setup();
    await expect(commitEdit(client, "p", {})).rejects.toMatchObject({
      message: "Your edit couldn't be prepared. Try again.",
    });
    expect(calls).toEqual([]);
  });
});

describe("restoreRevision", () => {
  it("commits what it staged and withdraws nothing", async () => {
    const { calls, restore } = setup();
    await expect(restore()).resolves.toBe(7);
    expect(calls.slice(1)).toEqual([["changes_commit", "staged-1"]]);
  });

  it.each([
    ["", undefined],
    [", even if that fails too", { code: "INTERNAL", message: "still full" }],
  ])("withdraws a restore it couldn't save, and reports why%s", async (_, reject) => {
    const { calls, restore } = setup({ commit: diskFull, reject });
    await expect(restore()).rejects.toBe(diskFull);
    expect(calls.at(-1)).toEqual(["changes_reject", "staged-1"]);
  });
});
