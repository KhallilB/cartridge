// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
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
