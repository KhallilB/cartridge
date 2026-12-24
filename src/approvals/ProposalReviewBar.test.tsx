// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { EntityRecord } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ProposalCard } from "./ProposalCard";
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
  it("renders Before/After field diffs with clear CastValue and fills on Approve", async () => {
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

    fireEvent.click(screen.getByRole("button", { name: "Approve" }));

    await waitFor(() => {
      expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-1",
      });
    });
    expect(onCommitted).toHaveBeenCalledWith(4);
    expect(container.querySelector('[data-cast-state="filled"]')).not.toBeNull();
  });

  it("shows a suggestion for several records, each under its own name", async () => {
    const edit = (id: string, value: number) => ({
      schema_id: "rom_sections",
      id,
      changes: { offset: { kind: "u32", value } },
    });
    const patches = [{ offset: 160, bytes: [192, 0, 0, 0] }];
    const several = (...edits: readonly object[]) =>
      makeProposal({
        id: `prop-${edits.length}`,
        patch_json: JSON.stringify({ kind: "byte_patches", patches, edits }),
      });
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name !== "entity_get_batch") return { rev: 4 };
      const other = { ...RECORD.fields, title: { kind: "text", value: "INTRO" } };
      const records = [{ schema_id: "rom_sections", id: "hdr-intro", fields: other }];
      return { project_id: "proj-1", rev: params.rev, records };
    });
    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={SCHEMA}
        record={RECORD}
        subject="OLD_NAME"
        proposals={[
          several(edit("hdr-intro", 170), edit("hdr-title", 192)),
          several(edit("hdr-intro", 170)),
        ]}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );

    // The second one doesn't touch the open record.
    const card = screen.getByRole("article", { name: "Suggestion for 2 records" });
    const intro = within(await within(card).findByRole("group", { name: "INTRO" }));
    const title = within(within(card).getByRole("group", { name: "OLD_NAME" }));
    expect(intro.getByText("160")).toBeTruthy();
    expect((intro.getByLabelText("Offset") as HTMLInputElement).value).toBe("170");
    expect((title.getByLabelText("Offset") as HTMLInputElement).value).toBe("192");
    // Only one record can be edited here, and the edited copy would drop the others.
    expect((title.getByLabelText("Offset") as HTMLInputElement).readOnly).toBe(true);

    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-2",
      }),
    );
  });

  it("shows every record as it is now, even in an out-of-date suggestion", async () => {
    const edit = (id: string) => ({ schema_id: "rom_sections", id, changes: {} });
    const edits = [edit("hdr-title"), edit("hdr-intro")];
    const invokeCommand = vi.fn(async (_name: string, params: Record<string, unknown>) => ({
      project_id: "proj-1",
      rev: params.rev,
      records: [{ ...RECORD, id: "hdr-intro" }],
    }));
    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={5}
        schema={SCHEMA}
        record={RECORD}
        proposals={[
          makeProposal({
            patch_json: JSON.stringify({ kind: "byte_patches", patches: [], edits }),
          }),
        ]}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );
    // Both have the same name, so each also gets its number.
    const names = ["hdr-title", "hdr-intro"].map((id) => `OLD_NAME (record ${id} in ROM Sections)`);
    for (const name of names) expect(await screen.findByRole("group", { name })).toBeTruthy();
    expect(invokeCommand.mock.calls.map(([, params]) => params.rev)).toEqual([5]);
  });

  it("won't approve a suggestion with damaged detail, but can reject it", async () => {
    const invokeCommand = vi.fn().mockResolvedValue({});
    const onRejected = vi.fn();
    const patch_json =
      '{"kind":"byte_patches","patches":[{"offset":160,"bytes":[192,0]}],"edits":[{"id":"7"}]}';
    render(
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        proposal={makeProposal({ patch_json })}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
        onRejected={onRejected}
      />,
    );
    expect(screen.getByText("Changes 2 bytes in 1 place")).toBeTruthy();
    expect(screen.getByText(/This suggestion can't be read/)).toBeTruthy();
    expect(screen.getByText("Can't be read")).toBeTruthy();
    const approve = screen.getByRole("button", { name: "Approve" }) as HTMLButtonElement;
    expect(approve.disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    await waitFor(() => expect(onRejected).toHaveBeenCalledWith("prop-1"));
    expect(invokeCommand.mock.calls.map(([name]) => name)).toEqual(["changes_reject"]);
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

    expect(screen.getByText(/made for v3, the game is/)).toBeTruthy();
    expect(screen.getByText(/^Expired\b.+/)).toBeTruthy();
    const approveButtons = screen.getAllByRole("button", { name: "Approve" });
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
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        proposal={replaceProp}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );

    expect(screen.getByText(/2,048 bytes changed/)).toBeTruthy();
    expect(screen.getByText(/entity_edit, map_view/)).toBeTruthy();

    const approveBtn = screen.getByRole("button", {
      name: "Approve",
    }) as HTMLButtonElement;
    expect(approveBtn.disabled).toBe(true);

    fireEvent.click(screen.getByRole("switch", { name: /replaces the whole game/ }));
    expect(approveBtn.disabled).toBe(false);

    fireEvent.click(approveBtn);
    await waitFor(() => {
      expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-bps",
      });
    });
  });

  it("stages and approves the edited value, then retires the original suggestion", async () => {
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_propose") return { id: "prop-edited" };
      return name === "changes_commit" ? { rev: 4 } : { id: params.proposal_id };
    });
    const onCommitted = vi.fn();
    render(
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        schemas={[SCHEMA]}
        records={[RECORD]}
        proposal={makeProposal()}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
        onCommitted={onCommitted}
      />,
    );
    const offset = screen.getByLabelText("Offset");
    fireEvent.change(offset, { target: { value: "200" } });
    fireEvent.blur(offset);
    fireEvent.click(screen.getByRole("button", { name: "Approve with edits" }));

    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(4));
    expect(invokeCommand.mock.calls.map(([name, params]) => [name, params.proposal_id])).toEqual([
      ["entity_propose", undefined],
      ["changes_commit", "prop-edited"],
      ["changes_reject", "prop-1"],
    ]);
    expect(invokeCommand.mock.calls[0]?.[1]).toMatchObject({
      entity_id: "hdr-title",
      expected_revision: 3,
      fields: { offset: { kind: "u32", value: 200 }, title: { kind: "text", value: "NEW_NAME" } },
    });
  });

  it("withdraws the edited copy when it can't be saved", async () => {
    const invokeCommand = vi.fn(async (name: string, _params: Record<string, unknown>) => {
      if (name === "entity_propose") return { id: "prop-edited" };
      if (name === "changes_commit") throw { code: "INTERNAL", message: "disk is full" };
      return {};
    });
    render(
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        schemas={[SCHEMA]}
        records={[RECORD]}
        proposal={makeProposal()}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );
    const offset = screen.getByLabelText("Offset");
    fireEvent.change(offset, { target: { value: "200" } });
    fireEvent.blur(offset);
    fireEvent.click(screen.getByRole("button", { name: "Approve with edits" }));

    expect(await screen.findByText("disk is full")).toBeTruthy();
    expect(
      invokeCommand.mock.calls
        .filter(([name]) => name === "changes_reject")
        .map(([, params]) => params.proposal_id),
    ).toEqual(["prop-edited"]);
  });

  it("keeps Enter in a suggestion's number box from saving the record around it", () => {
    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={SCHEMA}
        record={RECORD}
        proposals={[makeProposal()]}
        client={makeClient()}
        nowMs={1_900_000}
      />,
    );
    const enter = (target: HTMLElement) => fireEvent.keyDown(target, { key: "Enter" });
    expect(enter(screen.getByLabelText("Offset"))).toBe(false);
    expect(enter(screen.getByRole("button", { name: "Approve" }))).toBe(true);
  });

  it("says why it expired if that happens while the card is open", () => {
    const card = (nowMs?: number) => (
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        schemas={[SCHEMA]}
        records={[RECORD]}
        proposal={makeProposal()}
        client={makeClient()}
        nowMs={nowMs}
      />
    );
    const clock = vi.spyOn(Date, "now").mockReturnValue(1_900_000);
    render(card());
    clock.mockReturnValue(2_100_000);
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(screen.queryByText("Waiting for you")).toBeNull();
    clock.mockRestore();
  });

  it("names the checkpoint it would restore", () => {
    const proposal = makeProposal({
      patch_json: JSON.stringify({ kind: "checkpoint_rewind", checkpoint_id: "chk-7" }),
    });
    const checkpoint = {
      id: "chk-7",
      project_id: "proj-1",
      rev: 2,
      label: "Before the boss",
      kind: "manual" as const,
      summary: "",
      blob_sha256: "sha",
      created_at: 1,
    };
    const props = { projectId: "proj-1", headRev: 3, proposal, nowMs: 1_900_000 };
    const { rerender } = render(<ProposalCard {...props} />);
    expect(screen.getByText(/checkpoint chk-7/)).toBeTruthy();
    rerender(<ProposalCard {...props} checkpoints={[checkpoint]} />);
    expect(screen.getByText(/"Before the boss" \(v2\)/)).toBeTruthy();
  });
});
