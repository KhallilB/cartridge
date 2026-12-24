// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDisplay, ProposalSummary } from "../ipc/types";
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
  expect(
    screen.getByText('Edited values that changed. Turn on "Show bytes" to see every change.'),
  ).toBeTruthy();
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

it("says only edited values were compared when none of them differ", async () => {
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
  const empty = await screen.findByText(/^No edited values differ between these versions\./);
  expect(empty.textContent).toBe(
    'No edited values differ between these versions. Other values may have changed. Turn on "Show bytes" to see every change.',
  );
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

it("lists committed changes to several records by name", async () => {
  const display = { short_label: null, group: null, member: null, names: null, picture: null };
  const u8 = (name: string, label: string, shown: Partial<FieldDisplay>) => ({
    name,
    label,
    field_type: { kind: "u8" as const },
    constraints,
    display: { ...display, technical: false, ...shown },
  });
  const trainers: EntitySchema = {
    id: "trainers",
    label: "Trainers",
    fields: [
      { name: "name", label: "Name", field_type: { kind: "text", max_len: 12 }, constraints },
      u8("job", "Trainer Job", { short_label: "Job", names: "jobs" }),
      u8("ally_1", "Ally 2 Level", { short_label: "Level", group: "Allies", member: 1 }),
    ],
  };
  const several: ProposalSummary = {
    ...committed,
    patch_json:
      '{"kind":"byte_patches","patches":[{"offset":1,"bytes":[2]},{"offset":9,"bytes":[2,30]}],"edits":[{"schema_id":"trainers","id":"4","changes":{"job":{"kind":"u8","value":2}}},{"schema_id":"trainers","id":"9","changes":{"job":{"kind":"u8","value":7},"ally_1":{"kind":"u8","value":30}}}]}',
  };
  // The job's own name changed between the versions, and job 7 has none.
  const jobs = [
    ["Hiker", "Guard"],
    ["Rambler", null],
  ] as const;
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => {
      const now = params.rev === 0 ? 0 : 1;
      const person = (id: string, name: string, job: number, level: number) => ({
        schema_id: "trainers",
        id,
        fields: {
          name: { kind: "text", value: name },
          job: { kind: "u8", value: job },
          ally_1: { kind: "u8", value: level },
        },
      });
      const [first, second] = jobs[now];
      return {
        project_id: "p",
        rev: params.rev,
        records: [
          person("4", "Sawyer", now ? 2 : 1, 5),
          person("9", "May", now ? 7 : 3, now ? 30 : 20),
        ],
        names: [{ job: first }, second ? { job: second } : {}],
      };
    },
  };
  render(
    <FieldChanges
      client={client}
      projectId="p"
      fromRev={0}
      toRev={1}
      edited={editedFields([several])}
      schemas={[trainers]}
      onOpenEntity={() => {}}
    />,
  );
  await screen.findByRole("table");
  const rows = screen.getAllByRole("row").slice(1);
  expect(rows.map((row) => [...row.children].map((cell) => cell.textContent))).toEqual([
    ["Sawyer", "Trainer Job", "Hiker", "Rambler"],
    ["May", "Trainer Job", "Guard", "7"],
    ["May", "Ally 2 Level", "20", "30"],
  ]);
});

it("tells changed records with the same name apart", async () => {
  const edit = (id: string) =>
    `{"schema_id":"enemies","id":"${id}","changes":{"level":{"kind":"u8","value":12}}}`;
  const patch_json = `{"kind":"byte_patches","patches":[{"offset":1,"bytes":[12]}],"edits":[${["3", "5", "8"].map(edit)}]}`;
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (_name, params) => ({
      project_id: "p",
      rev: params.rev,
      records: ["3", "5", "8"].map((id) => ({
        schema_id: "enemies",
        id,
        fields: {
          name: { kind: "text", value: id === "8" ? "Boss" : "Grunt" },
          level: { kind: "u8", value: params.rev === 0 ? 8 : 12 },
        },
      })),
    }),
  };
  const onOpenEntity = vi.fn();
  render(
    <FieldChanges
      client={client}
      projectId="p"
      fromRev={0}
      toRev={1}
      edited={editedFields([{ ...committed, patch_json }])}
      schemas={schemas}
      onOpenEntity={onOpenEntity}
    />,
  );
  await screen.findByRole("table");
  const headers = screen.getAllByRole("rowheader").map((cell) => cell.textContent);
  expect(headers).toEqual(["Grunt (record 3 in Enemies)", "Grunt (record 5 in Enemies)", "Boss"]);
  // The record itself opens under its plain name.
  fireEvent.click(screen.getByRole("button", { name: "Open Grunt (record 5 in Enemies)" }));
  expect(onOpenEntity).toHaveBeenCalledWith({ schemaId: "enemies", entityId: "5", label: "Grunt" });
});

it("shows the changes at once, and which record it is when an unchanged one has the same name", async () => {
  let answer = () => {};
  const searched = new Promise<void>((resolve) => {
    answer = resolve;
  });
  const grunt = (id: string, level: number) => ({
    schema_id: "enemies",
    id,
    fields: { name: { kind: "text", value: "Grunt" }, level: { kind: "u8", value: level } },
  });
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    const { rev } = params;
    if (name === "entity_get_batch")
      return { project_id: "p", rev, records: [grunt("0", rev === 0 ? 8 : 12)] };
    await searched;
    const items = ["0", "3"].map((id) => ({ id, label: "Grunt", schema_id: "enemies", rev }));
    return {
      project_id: "p",
      rev,
      schema_id: "enemies",
      items: [...items, { id: "4", label: "Grunt Chief", schema_id: "enemies", rev }],
      total: 3,
      offset: 0,
      limit: 100,
      truncated: false,
      next_offset: null,
    };
  });
  render(
    <FieldChanges
      client={{
        mode: "preview",
        listCommands: async () => [],
        subscribeStudioEvents: () => () => {},
        invokeCommand: invokeCommand as StudioClient["invokeCommand"],
      }}
      projectId="p"
      fromRev={0}
      toRev={1}
      edited={editedFields([committed])}
      schemas={schemas}
      onOpenEntity={() => {}}
    />,
  );
  const header = await screen.findByRole("rowheader");
  expect(header.textContent).toBe("Grunt");
  // Its room is already there, so nothing moves when it comes.
  const room = header.querySelector<HTMLElement>("[data-longest]")?.dataset.longest;
  expect(room).toBe("Grunt (record 0 in Enemies)");
  const open = within(header).getByRole("button");
  open.focus();
  answer();
  await waitFor(() => expect(header.textContent).toBe("Grunt (record 0 in Enemies)"));
  expect(document.activeElement).toBe(open);
});
