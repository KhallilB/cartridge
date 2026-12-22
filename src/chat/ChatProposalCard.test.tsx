// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ChatProposalCard } from "./ChatProposalCard";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const SCHEMA: EntitySchema = {
  id: "stats",
  label: "Stats",
  fields: [
    {
      name: "hp",
      label: "Hit Points",
      field_type: { kind: "u16" },
      constraints: { min: 0, max: 999, readonly: false },
    },
  ],
};

const makeProp = (id: string, entityId: string, val: number): ProposalSummary => ({
  id,
  project_id: "proj-1",
  request_id: `req-${id}`,
  expected_revision: 2,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    schema_id: "stats",
    entity_id: entityId,
    fields: { hp: { kind: "u16", value: val } },
    patches: [{ offset: 16, bytes: [val, 0] }],
  }),
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 100,
});

function makeClient(invoke: StudioClient["invokeCommand"]): StudioClient {
  return {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: invoke,
    subscribeStudioEvents: () => () => {},
  };
}

describe("ChatProposalCard", () => {
  it("loads entity context at expected_revision and handles approve/reject", async () => {
    const p1 = makeProp("prop-1", "e1", 42);
    const invoke = vi.fn<StudioClient["invokeCommand"]>(async (name) => {
      if (name === "entity_get") {
        return {
          project_id: "proj-1",
          rev: 2,
          record: { schema_id: "stats", id: "e1", fields: { hp: { kind: "u16", value: 30 } } },
        };
      }
      if (name === "changes_commit") return { rev: 3 };
      return {};
    });
    const onCommitted = vi.fn();

    render(
      <ChatProposalCard
        client={makeClient(invoke)}
        projectId="proj-1"
        headRev={2}
        proposal={p1}
        schemas={[SCHEMA]}
        onCommitted={onCommitted}
      />,
    );

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("entity_get", {
        project_id: "proj-1",
        schema_id: "stats",
        entity_id: "e1",
        rev: 2,
      }),
    );
    expect(await screen.findByText("30")).toBeTruthy();
    expect(screen.getByText("Hit Points", { selector: ".crt-diff-label" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /Reject/i }));
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(2));
    expect(invoke).toHaveBeenCalledWith("changes_reject", {
      project_id: "proj-1",
      proposal_id: "prop-1",
      reason: "Rejected by user",
    });

    fireEvent.click(screen.getByRole("button", { name: /Approve/i }));
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(3));
    expect(invoke).toHaveBeenCalledWith("changes_commit", {
      project_id: "proj-1",
      proposal_id: "prop-1",
    });
  });

  it("renders safely when entity_get fails to load context", async () => {
    const p1 = makeProp("prop-1", "e1", 42);
    const invoke = vi.fn<StudioClient["invokeCommand"]>(async () => {
      throw { code: "NOT_FOUND", message: "missing record" };
    });

    render(
      <ChatProposalCard
        client={makeClient(invoke)}
        projectId="proj-1"
        headRev={2}
        proposal={p1}
        schemas={[SCHEMA]}
      />,
    );

    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    expect(screen.getByRole("article", { name: "Suggestion for Stats e1" })).toBeTruthy();
    expect(screen.getByText("Hit Points", { selector: ".crt-diff-label" })).toBeTruthy();
  });

  it("guards approval through onBeforeApprove before calling changes_commit", async () => {
    const p1 = makeProp("prop-1", "e1", 42);
    const invoke = vi.fn<StudioClient["invokeCommand"]>(async () => ({ rev: 3 }));
    const guard = vi.fn();

    render(
      <ChatProposalCard
        client={makeClient(invoke)}
        projectId="proj-1"
        headRev={2}
        proposal={p1}
        schemas={[SCHEMA]}
        onBeforeApprove={guard}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /Approve/i }));
    expect(guard).toHaveBeenCalledTimes(1);
    expect(invoke.mock.calls.filter(([n]) => n === "changes_commit")).toHaveLength(0);

    const proceed = guard.mock.calls[0]?.[0] as (() => void) | undefined;
    proceed?.();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-1",
      }),
    );
  });

  it("offers no comparison for a saved checkpoint, which makes no new version", () => {
    const links = { openEntity: vi.fn(), openBytes: vi.fn(), openChanges: vi.fn() };
    const patch = { kind: "checkpoint_pin", rev: 2, label: "Start" };
    render(
      <ChatProposalCard
        client={makeClient(vi.fn())}
        projectId="proj-1"
        headRev={2}
        proposal={{
          ...makeProp("prop-1", "e1", 1),
          patch_json: JSON.stringify(patch),
          status: "committed",
        }}
        schemas={[SCHEMA]}
        links={links}
      />,
    );
    expect(screen.getByText(/checkpoint "Start"/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "View changes" })).toBeNull();
  });
});
