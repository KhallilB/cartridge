// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { useNames } from "./useNames";

it("leaves out only the lists that can't be read or are empty", async () => {
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, { list, project_id, rev }) => {
      if (list === "broken") throw { code: "INVALID_PARAMS", message: "damaged table" };
      if (list === "empty") return { project_id, rev, list, names: [] };
      return { project_id, rev, list, names: [{ value: 0, name: "Guard" }] };
    },
  };
  const lists = ["kinds", "broken", "empty"];
  const { result } = renderHook(() => useNames(client, "p1", 2, lists));
  expect(result.current).toBeNull();
  await waitFor(() =>
    expect(result.current).toEqual(new Map([["kinds", [{ value: 0, name: "Guard" }]]])),
  );
});

it("reads each list once for all who need it, and again after a failure", async () => {
  let broken = true;
  const invokeCommand = vi.fn<StudioClient["invokeCommand"]>(
    async (_name, { list, project_id, rev }) => {
      if (list === "ranks" && broken) throw { code: "INTERNAL", message: "busy" };
      return { project_id, rev, list, names: [{ value: 0, name: "Guard" }] };
    },
  );
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand,
  };
  const read = async (rev: number) => {
    const { result } = renderHook(() => useNames(client, "p1", rev, ["kinds", "ranks"]));
    await waitFor(() => expect(result.current).not.toBeNull());
    return [...(result.current?.keys() ?? [])];
  };
  const asked = () => invokeCommand.mock.calls.map(([, { list, rev }]) => `${list} ${rev}`);
  expect(await Promise.all([read(2), read(2)])).toEqual([["kinds"], ["kinds"]]);
  expect(asked()).toEqual(["kinds 2", "ranks 2"]);

  broken = false;
  expect(await read(2)).toEqual(["kinds", "ranks"]);
  await read(3);
  expect(asked().slice(2)).toEqual(["ranks 2", "kinds 3", "ranks 3"]);
});

it("keeps the lists of a project's newest two versions only", async () => {
  const invokeCommand = vi.fn<StudioClient["invokeCommand"]>(
    async (_name, { list, project_id, rev }) => ({
      project_id,
      rev,
      list,
      names: [{ value: 0, name: "Guard" }],
    }),
  );
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand,
  };
  const read = async (project: string, rev: number) => {
    const { result } = renderHook(() => useNames(client, project, rev, ["kinds"]));
    await waitFor(() => expect(result.current?.get("kinds")).toHaveLength(1));
  };
  const asked = () => invokeCommand.mock.calls.map(([, { project_id, rev }]) => [project_id, rev]);
  await read("p2", 0);
  for (const rev of [1, 2, 10]) await read("p1", rev);
  invokeCommand.mockClear();
  // An older version is read again, and never pushes out a newer one.
  for (const rev of [1, 2, 10, 1]) await read("p1", rev);
  await read("p2", 0);
  expect(asked()).toEqual([
    ["p1", 1],
    ["p1", 1],
  ]);
});
