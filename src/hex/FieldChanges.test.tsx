// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { FieldChanges, editedFields } from "./FieldChanges";

afterEach(cleanup);

const constraints = { min: null, max: null, readonly: false };
const schemas: readonly EntitySchema[] = [
  {
    id: "enemies",
    label: "Enemies",
    fields: [
      { name: "name", label: "Name", field_type: { kind: "text", max_len: 12 }, constraints },
      { name: "level", label: "Level", field_type: { kind: "u8" }, constraints },
      { name: "hp", label: "Hit points", field_type: { kind: "u8" }, constraints },
    ],
  },
];
const committed: ProposalSummary = {
  id: "p1",
  project_id: "p",
  request_id: "r1",
  expected_revision: 0,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    patches: [{ offset: 512, bytes: [12] }],
    schema_id: "enemies",
    entity_id: "0",
    fields: { level: { kind: "u8", value: 12 }, hp: { kind: "u8", value: 90 } },
  }),
  status: "committed",
  reject_reason: null,
  expires_at: 0,
  created_at: 0,
};

it("shows a changed field before and after, leaves out an undone one, and opens the record", async () => {
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => ({
      project_id: "p",
      rev: params?.rev,
      records: [
        {
          schema_id: "enemies",
          id: "0",
          fields: {
            name: { kind: "text", value: "Moss Guard" },
            level: { kind: "u8", value: params?.rev === 0 ? 8 : 12 },
            hp: { kind: "u8", value: 40 },
          },
        },
      ],
    }),
  };
  const onOpenEntity = vi.fn();
  render(
    <FieldChanges
      client={client}
      projectId="p"
      fromRev={0}
      toRev={2}
      edited={editedFields([committed])}
      schemas={schemas}
      onOpenEntity={onOpenEntity}
    />,
  );
  const open = await screen.findByRole("button", { name: "Open Moss Guard" });
  const [, row, ...others] = screen.getAllByRole("row");
  expect(others).toHaveLength(0);
  expect([...(row?.children ?? [])].map((cell) => cell.textContent)).toEqual([
    "Moss Guard",
    "Level",
    "8",
    "12",
  ]);
  fireEvent.click(open);
  expect(onOpenEntity).toHaveBeenCalledWith({
    schemaId: "enemies",
    entityId: "0",
    label: "Moss Guard",
  });
});

it("doesn't claim nothing else changed when no edited field differs", async () => {
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => ({ project_id: "p", rev: params?.rev, records: [] }),
  };
  render(
    <FieldChanges
      client={client}
      projectId="p"
      fromRev={0}
      toRev={2}
      edited={editedFields([committed])}
      schemas={schemas}
      onOpenEntity={() => {}}
    />,
  );
  expect(await screen.findByText(/Other changes may exist/)).toBeTruthy();
});

it("skips an edited field missing from both versions but shows one that appeared", async () => {
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => ({
      project_id: "p",
      rev: params?.rev,
      records: [
        {
          schema_id: "enemies",
          id: "0",
          fields: params?.rev === 0 ? {} : { hp: { kind: "u8", value: 40 } },
        },
      ],
    }),
  };
  render(
    <FieldChanges
      client={client}
      projectId="p"
      fromRev={0}
      toRev={2}
      edited={editedFields([committed])}
      schemas={schemas}
      onOpenEntity={() => {}}
    />,
  );
  await screen.findByRole("table");
  const [, row, ...others] = screen.getAllByRole("row");
  expect(others).toHaveLength(0);
  expect([...(row?.children ?? [])].slice(1).map((cell) => cell.textContent)).toEqual([
    "Hit points",
    "—",
    "40",
  ]);
});
