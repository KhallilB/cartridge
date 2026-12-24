// @vitest-environment jsdom
import { cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { versionOption } from "./VersionLine";
import { useVersionNames } from "./useVersionNames";

afterEach(cleanup);

type Page = { project_id: string; before_rev: number; limit: number };

/** Gives back at most `most` versions at a time, as the runtime does with long names. */
function setup(headRev: number, { most = 200, answer = (reply: unknown) => reply } = {}) {
  const invokeCommand = vi.fn(async (_: string, params: unknown) => {
    const { project_id, before_rev, limit } = params as Page;
    const from = Math.max(0, before_rev - Math.min(limit, most));
    return answer(
      Array.from({ length: before_rev - from }, (_, i) => ({
        rev: from + i,
        name: `${project_id} change ${from + i}`,
        name_by_agent: false,
      })),
    );
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const first = { projectId: "p", headRev, isShown: true };
  const hook = renderHook(
    (p: typeof first) => useVersionNames(client, p.projectId, p.headRev, p.isShown),
    { initialProps: first },
  );
  const asked = () =>
    invokeCommand.mock.calls.map(([, p]) => [(p as Page).before_rev, (p as Page).limit]);
  return { ...hook, asked, first };
}

describe("useVersionNames", () => {
  it("names hundreds of versions in a few requests, then only the new ones", async () => {
    const { result, asked, rerender, first } = setup(450, { most: 180 });
    await waitFor(() => expect(result.current.size).toBe(451));
    expect(asked()).toEqual([
      [451, 200],
      [271, 200],
      [91, 91],
    ]);
    rerender({ ...first, headRev: 452 });
    await waitFor(() => expect(result.current.get(452)?.name).toBe("p change 452"));
    expect(asked().slice(3)).toEqual([[453, 2]]);
  });

  it("keeps a first answer that comes after more versions were saved", async () => {
    const { result, asked, rerender, first } = setup(450);
    rerender({ ...first, headRev: 451 });
    rerender({ ...first, headRev: 452 });
    await waitFor(() => expect(result.current.size).toBe(453));
    expect(asked()).toEqual([
      [451, 200],
      [453, 2],
      [251, 200],
      [51, 51],
    ]);
  });

  it("keeps an answer that comes while nothing shows them", async () => {
    const { result, asked, rerender, first } = setup(2);
    rerender({ ...first, isShown: false });
    await waitFor(() => expect(result.current.size).toBe(3));
    rerender(first);
    expect(asked()).toHaveLength(1);
  });

  it("asks again for a version saved while a request was failing", async () => {
    let failing = true;
    const { result, asked, rerender, first } = setup(1, {
      answer: (reply) => {
        if (!failing) return reply;
        failing = false;
        throw new Error("offline");
      },
    });
    rerender({ ...first, headRev: 2 });
    await waitFor(() => expect(result.current.size).toBe(3));
    expect(asked()).toEqual([
      [2, 2],
      [3, 3],
    ]);
  });

  it("asks for nothing until a place shows them", async () => {
    const { result, asked, rerender, first } = setup(2);
    await waitFor(() => expect(result.current.size).toBe(3));
    rerender({ ...first, headRev: 3, isShown: false });
    expect(asked()).toHaveLength(1);
    rerender({ ...first, headRev: 3 });
    await waitFor(() => expect(result.current.size).toBe(4));
  });

  it("never shows one project's names in another", async () => {
    const { result, rerender, first } = setup(1);
    await waitFor(() => expect(result.current.size).toBe(2));
    rerender({ ...first, projectId: "q" });
    expect(result.current.size).toBe(0);
    await waitFor(() => expect(result.current.get(1)?.name).toBe("q change 1"));
  });

  it.each([
    ["can't be read", () => [{ rev: 1 }]],
    ["leaves out what was asked for", () => []],
  ])("asks once when the answer %s", async (_, answer) => {
    const { result, asked } = setup(1, { answer });
    await waitFor(() => expect(asked()).toHaveLength(1));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(asked()).toHaveLength(1);
    expect(result.current.size).toBe(0);
  });
});

describe("versionOption", () => {
  const names = new Map([
    [0, { rev: 0, name: "The original game", byAgent: false }],
    [1, { rev: 1, name: "Pier Ada: Level 12 to 21", byAgent: false }],
    [2, { rev: 2, name: "The tide comes in sooner", byAgent: true }],
  ]);
  it.each([
    [0, "The original game"],
    [1, "Pier Ada: Level 12 to 21 · v1"],
    [2, "The agent says: The tide comes in sooner · v2"],
    [3, "v3"],
  ])("calls version %i %s", (rev, text) => expect(versionOption(rev, names)).toBe(text));
});
