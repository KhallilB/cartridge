// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
      capabilities={[]}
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

it("starts from the first page again after a new version or another search", async () => {
  const offsets: unknown[] = [];
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => {
      offsets.push([params?.rev, params?.offset]);
      const first = params?.offset === 0;
      const label = `${first ? "Moss Guard" : "Tide Priest"} v${params?.rev}`;
      return {
        ...params,
        items: [{ id: first ? "0" : "1", label }],
        total: 2,
        truncated: first,
        next_offset: first ? 1 : null,
      };
    },
  };
  const at = (headRev: number, query = "") => (
    <EntityExplorer
      client={client}
      projectId="p"
      headRev={headRev}
      schemas={schemas}
      capabilities={[]}
      view={{ schemaId: "enemies", query }}
      onViewChange={() => {}}
      onSelect={() => {}}
    />
  );
  const { rerender } = render(at(0));
  fireEvent.click(await screen.findByRole("button", { name: /Show more/ }));
  expect(await screen.findByRole("button", { name: /Tide Priest v0/ })).toBeTruthy();

  rerender(at(1));
  expect(await screen.findByRole("button", { name: /Moss Guard v1/ })).toBeTruthy();
  await waitFor(() => expect(screen.queryByText(/v0/)).toBeNull());
  expect(offsets).toEqual([
    [0, 0],
    [0, 1],
    [1, 0],
  ]);

  fireEvent.click(screen.getByRole("button", { name: /Show more/ }));
  await screen.findByRole("button", { name: /Tide Priest v1/ });
  rerender(at(1, "moss"));
  await waitFor(() => expect(screen.queryByText(/Tide Priest/)).toBeNull());
  rerender(at(1));
  await waitFor(() => expect(offsets).toHaveLength(6));
  expect(offsets.at(-1)).toEqual([1, 0]);
  expect(await screen.findByRole("button", { name: /Moss Guard v1/ })).toBeTruthy();
});

it.each([
  ["Cartridge doesn't know this game yet"],
  [
    "Cartridge knows a different version of Lantern Keep. Start a project from that version to see its records",
  ],
  [
    "A change moved something Cartridge needs to read this game's records. Go back to an earlier version to see them again",
  ],
  ["Cartridge can't read the records in this copy of Lantern Keep"],
])("says why there are no records, then what still works: %s", (reason) => {
  render(
    <EntityExplorer
      client={{} as StudioClient}
      projectId="p"
      headRev={0}
      schemas={[]}
      capabilities={[{ kind: "entity_read", available: false, reason }]}
      view={{ schemaId: null, query: "" }}
      onViewChange={() => {}}
      onSelect={() => {}}
    />,
  );
  const text = `${reason}. You can still play it and look at its bytes. You can ask an agent for a change in your own words, once you connect one.`;
  expect(screen.getByText(text)).toBeTruthy();
});
