// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import type { StudioClient } from "../ipc/client";
import { useNames } from "./useNames";

it("leaves out only the list that can't be read", async () => {
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, { list, project_id, rev }) => {
      if (list === "broken") throw { code: "INVALID_PARAMS", message: "damaged table" };
      return { project_id, rev, list, names: [{ value: 0, name: "Guard" }] };
    },
  };
  const lists = ["kinds", "broken"];
  const { result } = renderHook(() => useNames(client, "p1", 2, lists));
  await waitFor(() => expect(result.current.size).toBe(1));
  expect(result.current.get("kinds")).toEqual([{ value: 0, name: "Guard" }]);
});
