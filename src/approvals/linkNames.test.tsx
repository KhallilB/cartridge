// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ChatProposalCard } from "../chat/ChatProposalCard";
import { SchemaInspector } from "../inspector/SchemaInspector";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDescriptor, ProposalSummary } from "../ipc/types";
import { ProposalCard } from "./ProposalCard";
import { ProposalReviewBar } from "./ProposalReviewBar";

afterEach(cleanup);

const field = (name: string, label: string, target_schema: string, readonly = false) =>
  ({
    name,
    label,
    field_type: { kind: "entity_ref", target_schema },
    constraints: { min: null, max: null, readonly },
  }) satisfies FieldDescriptor;
const LEVERS: EntitySchema = {
  id: "levers",
  label: "Levers",
  fields: [field("script", "Script", "scripts"), field("room", "Room", "rooms", true)],
};
const link = (value: string) => ({ kind: "entity_ref", value });
const NAMES: Readonly<Record<string, string>> = {
  "0x001280": "Opens the gate",
  "0x0012c0": "Rings the bell",
  "4:1": "Boiler Room",
  "4:2": "Pump Room",
};
type Links = Readonly<Record<"script" | "room", string>>;

function studio(isNamed: boolean) {
  const view = (links: Links) => ({
    record: {
      schema_id: "levers",
      id: "7",
      label: "Red lever",
      fields: { script: link(links.script), room: link(links.room) },
    },
    names: isNamed ? { script: NAMES[links.script] ?? "", room: NAMES[links.room] ?? "" } : {},
    limits: {},
    outcome: null,
  });
  const before = { script: "0x001280", room: "4:1" };
  const after = { script: "0x0012c0", room: "4:2" };
  const invokeCommand = async (name: string): Promise<unknown> => {
    if (name === "changes_commit") return { rev: 4 };
    if (name === "entity_search") return new Promise(() => {});
    if (name !== "change_preview") throw { code: "NOT_FOUND", message: name };
    const edits = { script: link(after.script), room: link(after.room) };
    const record = { schema_id: "levers", entity_id: "7", notes: [], error: null, edits };
    return {
      project_id: "p1",
      rev: 3,
      records: [{ ...record, before: view(before), after: view(after) }],
    };
  };
  const client = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  } as unknown as StudioClient;
  const proposal: ProposalSummary = {
    id: "prop-1",
    project_id: "p1",
    request_id: "r1",
    expected_revision: 3,
    patch_json: JSON.stringify({
      kind: "byte_patches",
      patches: [{ offset: 4660, bytes: [7] }],
      schema_id: "levers",
      entity_id: "7",
      fields: { script: link(after.script), room: link(after.room) },
    }),
    status: "pending",
    reject_reason: null,
    expires_at: 0,
    created_at: 0,
  };
  const card = { client, projectId: "p1", headRev: 3, proposal, schemas: [LEVERS] };
  return { client, proposal, card, record: view(before).record };
}
/** Everything a person can read or hear, without what is behind a closed heading. */
const said = () => {
  const boxes = [...document.querySelectorAll<HTMLInputElement>("input:not([aria-hidden])")].map(
    (box) => box.value,
  );
  const labels = [...document.querySelectorAll("[aria-label]")].map((e) =>
    e.getAttribute("aria-label"),
  );
  return [document.body.textContent, ...boxes, ...labels].join("\n");
};
const PLACES = /0x|4:1|4:2/i;

describe.each(["the card", "the approval bar", "the chat"])("a changed link on %s", (where) => {
  const draw = (isNamed: boolean) => {
    const { card, proposal, record } = studio(isNamed);
    const { proposal: _, ...bar } = card;
    render(
      where === "the card" ? (
        <ProposalCard {...card} />
      ) : where === "the chat" ? (
        <ChatProposalCard {...card} romSize={undefined} />
      ) : (
        <ProposalReviewBar
          {...bar}
          proposals={[proposal]}
          schema={LEVERS}
          record={record as never}
        />
      ),
    );
  };

  it("goes by its name, before and after, also once saved", async () => {
    draw(true);
    await waitFor(() => expect(said()).toContain("Rings the bell"));
    expect(said()).toContain("Opens the gate");
    expect(said()).toContain("Boiler Room");
    expect(said()).toContain("Pump Room");
    expect(said()).not.toMatch(PLACES);
    const approve = await screen.findByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    await waitFor(() => expect(said()).toContain("was Opens the gate"));
    expect(said()).not.toMatch(PLACES);
  });

  it("says when it has no name, and doesn't show its place instead", async () => {
    draw(false);
    await waitFor(() => expect(said()).toContain("Record with no known name"));
    expect(said()).not.toMatch(PLACES);
  });
});

it("a link in the inspector goes by its name, or says that it has none", async () => {
  const { client, record } = studio(false);
  render(
    <SchemaInspector
      schema={LEVERS}
      record={record as never}
      rev={3}
      projectId="p1"
      client={client}
      capabilities={[{ kind: "entity_edit", available: true, reason: null }]}
    />,
  );
  await waitFor(() => expect(said()).toContain("Record with no known name"));
  expect(said()).not.toMatch(PLACES);
  expect(screen.getByRole<HTMLInputElement>("combobox", { name: "Script" }).value).toBe(
    "Record with no known name",
  );
  fireEvent.click(screen.getByRole("button", { name: "Technical details" }));
  await waitFor(() => expect(said()).toContain("0x001280"));
});
