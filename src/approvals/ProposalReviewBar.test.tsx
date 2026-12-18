// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { EntityRecord } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ProposalReviewBar } from "./ProposalReviewBar";

afterEach(cleanup);

const SCHEMA: EntitySchema = {
  id: "rom_sections",
  label: "ROM Sections",
  fields: [
    {
      name: "offset",
      label: "Offset",
      field_type: { kind: "u32" },
      constraints: { min: 0, max: 255, readonly: false },
    },
    {
      name: "title",
      label: "Title",
      field_type: { kind: "text", max_len: 16 },
      constraints: { min: null, max: null, readonly: false },
    },
  ],
};

const RECORD: EntityRecord = {
  schema_id: "rom_sections",
  id: "hdr-title",
  fields: {
    offset: { kind: "u32", value: 160 },
    title: { kind: "text", value: "OLD_NAME" },
  },
};

function makeClient(invokeCommand = vi.fn()): StudioClient {
  return {
    mode: "tauri",
    listCommands: vi.fn().mockResolvedValue([]),
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
}

function makeProposal(overrides: Partial<ProposalSummary> = {}): ProposalSummary {
  return {
    id: "prop-1",
    project_id: "proj-1",
    request_id: "req-1",
    expected_revision: 3,
    patch_json: JSON.stringify({
      kind: "byte_patches",
      schema_id: "rom_sections",
      entity_id: "hdr-title",
      fields: {
        offset: { kind: "u32", value: 192 },
        title: { kind: "text", value: "NEW_NAME" },
      },
      patches: [{ offset: 160, bytes: [192, 0, 0, 0] }],
    }),
    status: "pending",
    reject_reason: null,
    expires_at: 2_000,
    created_at: 1_700,
    ...overrides,
  };
}

describe("ProposalReviewBar", () => {
  it("renders Before/After field diffs with clear CastValue and fills on Approve & Materialize", async () => {
    const invokeCommand = vi.fn().mockResolvedValue({ rev: 4 });
    const onCommitted = vi.fn();
    const { container } = render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={SCHEMA}
        record={RECORD}
        proposals={[makeProposal()]}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
        onCommitted={onCommitted}
      />,
    );

    expect(screen.getByText("160")).toBeTruthy();
    expect(screen.getByText("OLD_NAME")).toBeTruthy();
    expect(screen.getByText("NEW_NAME")).toBeTruthy();
    const clearSurface = container.querySelector('[data-cast-state="clear"]');
    expect(clearSurface).not.toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Approve & Materialize" }));

    await waitFor(() => {
      expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-1",
      });
    });
    expect(onCommitted).toHaveBeenCalledWith(4);
    expect(container.querySelector('[data-cast-state="filled"]')).not.toBeNull();
  });

  it("rejects a proposal with outlined Reject action (icon + word)", async () => {
    const invokeCommand = vi.fn().mockResolvedValue({ id: "prop-1", status: "rejected" });
    const onRejected = vi.fn();
    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={SCHEMA}
        record={RECORD}
        proposals={[makeProposal()]}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
        onRejected={onRejected}
      />,
    );

    const rejectBtn = screen.getByRole("button", { name: "Reject" });
    expect(rejectBtn.querySelector("svg")).not.toBeNull();
    fireEvent.click(rejectBtn);

    await waitFor(() => {
      expect(invokeCommand).toHaveBeenCalledWith("changes_reject", {
        project_id: "proj-1",
        proposal_id: "prop-1",
        reason: "Rejected by user",
      });
    });
    expect(onRejected).toHaveBeenCalledWith("prop-1");
  });

  it("blocks Approve on stale, expired, and already-consumed proposals", () => {
    const invokeCommand = vi.fn();
    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={5}
        schema={SCHEMA}
        record={RECORD}
        proposals={[
          makeProposal({ id: "prop-stale", expected_revision: 3 }),
          makeProposal({ id: "prop-expired", expected_revision: 5, expires_at: 1_800 }),
          makeProposal({ id: "prop-done", expected_revision: 5, status: "committed" }),
        ]}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );

    expect(screen.getByText(/Out of date \(for r3, current is r5\)/)).toBeTruthy();
    expect(screen.getByText(/Expired — request a fresh proposal/)).toBeTruthy();
    const approveButtons = screen.getAllByRole("button", { name: "Approve & Materialize" });
    expect(approveButtons.length).toBe(2);
    for (const btn of approveButtons) {
      expect((btn as HTMLButtonElement).disabled).toBe(true);
    }
    expect(invokeCommand).not.toHaveBeenCalled();
  });

  it("requires reviewing bounded summary before enabling Approve on replace_rom proposals", async () => {
    const invokeCommand = vi.fn().mockResolvedValue({ rev: 4 });
    const replaceProp = makeProposal({
      id: "prop-bps",
      patch_json: JSON.stringify({
        kind: "replace_rom",
        blob_sha256: "b".repeat(64),
        source_rev: 1,
        changed_bytes: 2048,
        capabilities_lost: ["entity_edit", "map_view"],
      }),
    });

    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={SCHEMA}
        record={RECORD}
        proposals={[replaceProp]}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );

    expect(screen.getByText(/2,048 bytes changed/)).toBeTruthy();
    expect(screen.getByText(/entity_edit, map_view/)).toBeTruthy();

    const approveBtn = screen.getByRole("button", {
      name: "Approve & Materialize",
    }) as HTMLButtonElement;
    expect(approveBtn.disabled).toBe(true);

    fireEvent.click(screen.getByRole("switch", { name: /Acknowledge ROM replacement/i }));
    expect(approveBtn.disabled).toBe(false);

    fireEvent.click(approveBtn);
    await waitFor(() => {
      expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-bps",
      });
    });
  });
});
