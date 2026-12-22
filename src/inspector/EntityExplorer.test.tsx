// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema } from "../ipc/types";
import { EntityExplorer } from "./EntityExplorer";

afterEach(cleanup);

const schemas: readonly EntitySchema[] = [
  { id: "enemies", label: "Enemies", fields: [] },
  { id: "items", label: "Items", fields: [] },
];

it("never shows one kind's rows under another while the new list loads", async () => {
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => {
      if (params?.schema_id === "items") return new Promise(() => {});
      return {
        ...params,
        items: [{ id: "0", label: "Moss Guard" }],
        total: 1,
        truncated: false,
        next_offset: null,
      };
    },
  };
  const list = (schemaId: string) => (
    <EntityExplorer
      client={client}
      projectId="p"
      headRev={0}
      schemas={schemas}
      view={{ schemaId, query: "" }}
      onViewChange={() => {}}
      onSelect={() => {}}
    />
  );
  const { rerender } = render(list("enemies"));
  expect(await screen.findByRole("button", { name: /Moss Guard/ })).toBeTruthy();
  rerender(list("items"));
  expect(screen.queryByRole("button", { name: /Moss Guard/ })).toBeNull();
});
