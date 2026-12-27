// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { createRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { EntityRecord } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { type MadeUpRecord, previewMadeUp } from "../ipc/madeUpPatrols";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ProposalCard } from "./ProposalCard";
import { ProposalReviewBar, type ProposalReviewBarProps } from "./ProposalReviewBar";

afterEach(cleanup);

const SCHEMA: EntitySchema = {
  id: "rom_sections",
  label: "Game sections",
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

/** Answers `change_preview` from `others` and the open record; the rest goes to `invokeCommand`. */
function makeClient(
  invokeCommand: StudioClient["invokeCommand"] = vi.fn(),
  others: readonly EntityRecord[] = [],
): StudioClient {
  const view = (record: MadeUpRecord) => ({ record, names: {}, limits: {}, outcome: null });
  const find = (schemaId: string, id: string) =>
    [...others, RECORD].find((r) => r.schema_id === schemaId && r.id === id) ?? RECORD;
  return {
    mode: "tauri",
    listCommands: vi.fn().mockResolvedValue([]),
    invokeCommand: async (name, params) => {
      if (name !== "change_preview") return invokeCommand(name, params);
      const { project_id, rev, edits } = params;
      return { project_id, rev, records: previewMadeUp(edits, find, () => ({ view })) };
    },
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
  it("shows what each value was, and fills them with colour on Approve", async () => {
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
    const states = () =>
      [...container.querySelectorAll<HTMLElement>(".crt-value-row")].map((r) => r.dataset.state);
    expect(await screen.findByRole("button", { name: "Put offset back to 160" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Put title back to OLD_NAME" })).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe("NEW_NAME");
    expect(states()).toEqual(["proposed", "proposed"]);

    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(4));
    expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
      project_id: "proj-1",
      proposal_id: "prop-1",
    });
    expect(states()).toEqual(["committed", "committed"]);
    expect(screen.getByText("was OLD_NAME")).toBeTruthy();
  });

  it("puts the open record first when a suggestion covers others", async () => {
    const edit = (id: string, value: number) => ({
      schema_id: "rom_sections",
      id,
      changes: { offset: { kind: "u32", value } },
    });
    const several = (...edits: readonly object[]) =>
      makeProposal({
        id: `prop-${edits.length}`,
        patch_json: JSON.stringify({ kind: "byte_patches", patches: [], edits }),
      });
    const intro: EntityRecord = {
      ...RECORD,
      id: "hdr-intro",
      fields: { ...RECORD.fields, title: { kind: "text", value: "INTRO" } },
    };
    const client = makeClient(vi.fn(), [intro]);
    const asked = vi.spyOn(client, "invokeCommand");
    render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={SCHEMA}
        record={RECORD}
        proposals={[
          several(edit("hdr-intro", 170), edit("hdr-title", 192)),
          several(edit("hdr-intro", 170)),
        ]}
        client={client}
        nowMs={1_900_000}
      />,
    );

    // The second one doesn't touch the open record.
    const card = within(screen.getByRole("article", { name: "Suggestion for 2 records" }));
    await card.findByRole("group", { name: "INTRO" });
    const names = card.getAllByRole("heading", { level: 5 }).map((h) => h.textContent);
    expect(names).toEqual(["OLD_NAME", "INTRO"]);
    const offset = (name: string) =>
      within(card.getByRole("group", { name })).getByLabelText<HTMLInputElement>("Offset").value;
    expect([offset("OLD_NAME"), offset("INTRO")]).toEqual(["192", "170"]);
    expect(asked).toHaveBeenCalledTimes(1);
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
    fireEvent.click(screen.getByRole("button", { name: "Show bytes" }));
    expect(screen.getByText("Sets 2 bytes in 1 place")).toBeTruthy();
    expect(screen.getByText(/Part of this suggestion can't be read/)).toBeTruthy();
    expect(screen.getByText("Can't be read")).toBeTruthy();
    const approve = screen.getByRole("button", { name: "Approve" }) as HTMLButtonElement;
    expect(approve.disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    await waitFor(() => expect(onRejected).toHaveBeenCalledWith("prop-1"));
    const sent = invokeCommand.mock.calls.map(([name]) => name);
    expect(sent).toEqual(["rom_read_region", "changes_reject"]);
  });

  it("reports typed text that can't be read yet as unsaved, until it is put right", async () => {
    const pointer = (value: number) => ({ kind: "pointer" as const, value });
    const start = {
      name: "start",
      label: "Start",
      field_type: { kind: "pointer" as const },
      constraints: { min: null, max: null, readonly: false },
    };
    const patch_json = JSON.stringify({
      kind: "byte_patches",
      schema_id: "rom_sections",
      entity_id: "hdr-title",
      fields: { start: pointer(0x08000200) },
      patches: [{ offset: 160, bytes: [0] }],
    });
    const record = { ...RECORD, fields: { start: pointer(0x08000100) } };
    const onUnsavedChange = vi.fn();
    const { unmount } = render(
      <ProposalReviewBar
        projectId="proj-1"
        headRev={3}
        schema={{ ...SCHEMA, fields: [start] }}
        record={record}
        proposals={[makeProposal({ patch_json })]}
        client={makeClient(vi.fn(), [record])}
        nowMs={1_900_000}
        onUnsavedChange={onUnsavedChange}
      />,
    );
    const box = await screen.findByRole("textbox", { name: "Start" });
    expect(onUnsavedChange).toHaveBeenLastCalledWith("prop-1", false, "Game sections hdr-title");
    fireEvent.change(box, { target: { value: "0x08zz" } });
    expect(onUnsavedChange).toHaveBeenLastCalledWith("prop-1", true, "Game sections hdr-title");
    fireEvent.change(box, { target: { value: "0x08000200" } });
    expect(onUnsavedChange).toHaveBeenLastCalledWith("prop-1", false, "Game sections hdr-title");
    // A value is kept with the project's suggestions, so losing the card doesn't lose it.
    fireEvent.change(box, { target: { value: "0x08000300" } });
    expect(onUnsavedChange).toHaveBeenLastCalledWith("prop-1", false, "Game sections hdr-title");
    fireEvent.change(box, { target: { value: "0x08zz" } });
    expect(onUnsavedChange).toHaveBeenLastCalledWith("prop-1", true, "Game sections hdr-title");
    unmount();
    expect(onUnsavedChange).toHaveBeenLastCalledWith("prop-1", false, "Game sections hdr-title");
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

  it("lists only what can still wait, and blocks Approve on one that has expired", () => {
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

    expect(screen.queryByText(/made for v3, but the game is/)).toBeNull();
    expect(screen.getByText(/^It has expired\b.+/)).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Approve" }).disabled).toBe(true);
    expect(invokeCommand).not.toHaveBeenCalled();
  });

  describe("when the game moves on", () => {
    const after = createRef<HTMLOutputElement>();
    const at = (
      headRev: number,
      client: StudioClient,
      proposals = [makeProposal()],
      more: Partial<ProposalReviewBarProps> = {},
    ) => (
      <>
        <ProposalReviewBar
          projectId="proj-1"
          headRev={headRev}
          schema={SCHEMA}
          record={RECORD}
          proposals={proposals}
          client={client}
          nowMs={1_900_000}
          focusAfter={after}
          {...more}
        />
        <output ref={after} tabIndex={-1} />
        <button type="button">Elsewhere</button>
      </>
    );

    it("takes away a suggestion made for the last version, and keeps focus nearby", async () => {
      const client = makeClient();
      const { rerender } = render(at(3, client));
      (await screen.findByRole("textbox", { name: "Offset" })).focus();
      rerender(at(4, client));
      expect(screen.queryByRole("article")).toBeNull();
      expect(document.activeElement).toBe(after.current);
    });

    it("leaves focus alone if it was somewhere else", async () => {
      const client = makeClient();
      const { rerender } = render(at(3, client));
      await screen.findByRole("textbox", { name: "Offset" });
      rerender(at(4, client));
      expect(document.activeElement).toBe(document.body);
      rerender(at(3, client));
      await screen.findByRole("textbox", { name: "Offset" });
      const elsewhere = screen.getByRole("button", { name: "Elsewhere" });
      elsewhere.focus();
      rerender(at(4, client));
      expect(document.activeElement).toBe(elsewhere);
    });

    it("keeps one with the person's own edits, until they reject it", async () => {
      const client = makeClient();
      const other = makeProposal({ id: "prop-2" });
      const { rerender } = render(at(3, client, [makeProposal(), other]));
      const [box] = await screen.findAllByRole<HTMLInputElement>("textbox", { name: "Offset" });
      fireEvent.change(box as HTMLInputElement, { target: { value: "200" } });
      rerender(at(4, client, [makeProposal(), other]));
      const kept = within(screen.getByRole("article"));
      expect(kept.getByRole<HTMLInputElement>("textbox", { name: "Offset" }).value).toBe("200");
      expect(kept.getByText(/made for v3, but the game is/)).toBeTruthy();
      expect(kept.getByRole<HTMLButtonElement>("button", { name: "Reject" }).disabled).toBe(false);
      rerender(at(4, client, [makeProposal({ status: "rejected" }), other]));
      expect(screen.queryByRole("article")).toBeNull();
    });

    /** Presses Approve, and answers only when told to. */
    async function approving(more: Partial<ProposalReviewBarProps> = {}) {
      let settle = { yes: (_: object) => {}, no: (_: object) => {} };
      const answer = new Promise<object>((yes, no) => {
        settle = { yes, no };
      });
      const invokeCommand = vi.fn(() => answer);
      const client = makeClient(invokeCommand as StudioClient["invokeCommand"]);
      const { rerender } = render(at(3, client, undefined, more));
      const approve = await screen.findByRole<HTMLButtonElement>("button", { name: "Approve" });
      await waitFor(() => expect(approve.disabled).toBe(false));
      fireEvent.click(approve);
      await waitFor(() => expect(invokeCommand).toHaveBeenCalled());
      const moveOn = () => rerender(at(4, client, undefined, more));
      return { ...settle, moveOn };
    }

    it("keeps one that is being approved, and says why if that fails", async () => {
      const onUnsavedChange = vi.fn();
      const { no, moveOn } = await approving({ onUnsavedChange });
      moveOn();
      expect(screen.getByText("Saving")).toBeTruthy();
      await act(async () => no({ code: "REVISION_CONFLICT", message: "the game moved on" }));
      expect(screen.getByText("That didn't work.")).toBeTruthy();
      expect(screen.getByText(/made for v3, but the game is/)).toBeTruthy();
      expect(onUnsavedChange.mock.calls.filter(([, unsaved]) => unsaved)).toEqual([]);
    });

    it("keeps one whose approval failed because it had expired", async () => {
      const clock = vi.spyOn(Date, "now").mockReturnValue(1_900_000);
      const { no, moveOn } = await approving({ nowMs: undefined });
      clock.mockReturnValue(2_100_000);
      moveOn();
      await act(async () => no({ code: "PROPOSAL_EXPIRED", message: "expired" }));
      expect(screen.getByText("Expired")).toBeTruthy();
      expect(screen.getByText(/^It has expired\b/)).toBeTruthy();
      expect(screen.queryByText("That didn't work.")).toBeNull();
      clock.mockRestore();
    });

    it("lets one go that was approved", async () => {
      const { yes, moveOn } = await approving();
      moveOn();
      expect(screen.getByRole("article")).toBeTruthy();
      await act(async () => yes({ rev: 4 }));
      expect(screen.queryByRole("article")).toBeNull();
    });

    it("lets one go that was approved with edits, even before its original is turned down", async () => {
      const invokeCommand = vi.fn(async (name: string) => {
        if (name === "changes_reject") throw { code: "INTERNAL", message: "busy" };
        return name === "entity_propose" ? { id: "prop-own" } : { rev: 4 };
      });
      const client = makeClient(invokeCommand as StudioClient["invokeCommand"]);
      const { rerender } = render(at(3, client));
      const box = await screen.findByRole("textbox", { name: "Offset" });
      fireEvent.change(box, { target: { value: "200" } });
      fireEvent.click(screen.getByRole("button", { name: "Approve with edits" }));
      await screen.findByText("Approved");
      rerender(at(4, client));
      expect(screen.queryByRole("article")).toBeNull();
    });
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
    expect(screen.getByText(/^edit records, view maps$/)).toBeTruthy();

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
        proposal={makeProposal()}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
        onCommitted={onCommitted}
      />,
    );
    const offset = await screen.findByLabelText("Offset");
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
        proposal={makeProposal()}
        client={makeClient(invokeCommand)}
        nowMs={1_900_000}
      />,
    );
    const offset = await screen.findByLabelText("Offset");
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

  it("keeps Enter in a suggestion's number box from saving the record around it", async () => {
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
    expect(enter(await screen.findByLabelText("Offset"))).toBe(false);
    expect(enter(screen.getByRole("button", { name: "Approve" }))).toBe(true);
  });

  it("says why it expired if that happens while the card is open", async () => {
    const card = (nowMs?: number) => (
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        schemas={[SCHEMA]}
        proposal={makeProposal()}
        client={makeClient()}
        nowMs={nowMs}
      />
    );
    const clock = vi.spyOn(Date, "now").mockReturnValue(1_900_000);
    render(card());
    await screen.findByLabelText("Offset");
    clock.mockReturnValue(2_100_000);
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(screen.getAllByText(/^It has expired. Ask the agent for a new one/)).not.toHaveLength(0);
    expect(screen.queryByText("Waiting for you")).toBeNull();
    clock.mockRestore();
  });

  it.each([
    ["a little before the clock gets there", 1_999_990],
    ["on the very millisecond", 2_000_000],
  ])("says it expired even if the timer goes off %s", (_, early) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const clock = vi.spyOn(Date, "now").mockReturnValue(1_999_000);
    try {
      render(<ProposalCard projectId="proj-1" headRev={3} proposal={makeProposal()} />);
      clock.mockReturnValue(early);
      act(() => void vi.advanceTimersByTime(1_000));
      clock.mockReturnValue(2_000_050);
      act(() => void vi.advanceTimersByTime(50));
      expect(screen.getByText("Expired")).toBeTruthy();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      clock.mockRestore();
      vi.useRealTimers();
    }
  });

  it("calls version 0 the original game in a sentence", () => {
    const proposal = makeProposal({
      patch_json: JSON.stringify({ kind: "revert_to_revision", target_revision: 0 }),
    });
    render(<ProposalCard projectId="proj-1" headRev={3} proposal={proposal} nowMs={1_900_000} />);
    expect(screen.getByText("Restores the original game as a new version")).toBeTruthy();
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
    expect(screen.getByText(/^Restores a checkpoint as a new version$/)).toBeTruthy();
    rerender(<ProposalCard {...props} checkpoints={[checkpoint]} />);
    const words = 'Restores the checkpoint "Before the boss" (v2) as a new version';
    expect(screen.getByRole("article").textContent).toContain(words);
  });

  it("renders open editable ProposalCard suggesting one member field without mutation buttons or uninvolved slots", async () => {
    const u8 = (value: number) => ({ kind: "u8" as const, value });
    const orderList = (...nums: number[]) => ({
      kind: "list" as const,
      value: nums.map((value) => u8(value)),
    });
    const display = {
      short_label: null,
      group: "Crew",
      member: null,
      names: null,
      picture: null,
      technical: false,
    };
    const memberField = (slot: number, suffix: string, short_label: string) => ({
      name: `crew_${slot}_${suffix}`,
      label: `Member ${slot + 1} ${short_label.toLowerCase()}`,
      field_type: { kind: "u8" as const },
      constraints: { min: 1, max: 100, readonly: false },
      display: { ...display, short_label, member: slot, member_group: "Basics" },
    });
    const crewSchema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
        groups: ["Basics"],
      },
      fields: [
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...display, group: null, technical: true },
        },
        memberField(0, "lvl", "Level"),
        memberField(0, "hp", "HP"),
        memberField(0, "atk", "Attack"),
        memberField(1, "lvl", "Level"),
        memberField(1, "hp", "HP"),
        memberField(1, "atk", "Attack"),
      ],
    };
    const baseFields = {
      crew_order: orderList(0, 1),
      crew_0_lvl: u8(10),
      crew_0_hp: u8(30),
      crew_0_atk: u8(12),
      crew_1_lvl: u8(15),
      crew_1_hp: u8(40),
      crew_1_atk: u8(18),
    };
    const client: StudioClient = {
      mode: "tauri",
      listCommands: vi.fn().mockResolvedValue([]),
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (name, params) => {
        if (name !== "change_preview") return {};
        const edits = (params.edits as { fields: Record<string, unknown> }[])[0]?.fields ?? {};
        return {
          project_id: params.project_id,
          rev: params.rev,
          records: [
            {
              schema_id: "squads",
              entity_id: "0",
              before: {
                record: { schema_id: "squads", id: "0", fields: baseFields },
                names: {},
                limits: {},
                outcome: {
                  main: { picture: null, title: { text: "Deck Crew", field: null }, details: [] },
                  members: [
                    { picture: null, title: { text: "Helmsman", field: null }, details: [] },
                    { picture: null, title: { text: "Navigator", field: null }, details: [] },
                  ],
                },
              },
              after: {
                record: { schema_id: "squads", id: "0", fields: { ...baseFields, ...edits } },
                names: {},
                limits: {},
                outcome: {
                  main: { picture: null, title: { text: "Deck Crew", field: null }, details: [] },
                  members: [
                    { picture: null, title: { text: "Helmsman", field: null }, details: [] },
                    { picture: null, title: { text: "Navigator", field: null }, details: [] },
                  ],
                },
              },
              notes: [],
              error: null,
            },
          ],
        };
      },
    };
    const proposal = makeProposal({
      patch_json: JSON.stringify({
        kind: "byte_patches",
        patches: [],
        edits: [{ schema_id: "squads", id: "0", changes: { crew_1_lvl: u8(25) } }],
      }),
    });

    render(
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        schemas={[crewSchema]}
        proposal={proposal}
        client={client}
        nowMs={1_900_000}
      />,
    );

    const navTrigger = await screen.findByRole("button", { name: /2\. Navigator/ });
    expect(navTrigger).toBeTruthy();
    // Uninvolved slot 1 (Helmsman) must not render an empty accordion item.
    expect(screen.queryByRole("button", { name: /1\. Helmsman/ })).toBeNull();
    // Mutation controls must not be exposed when order_field is outside `only`.
    expect(screen.queryByRole("button", { name: /Add member/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Remove/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Move .* up/i })).toBeNull();
    // Suggested field on slot 2 remains editable on the open card.
    const lvlInput = screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
    expect(lvlInput.value).toBe("25");
    fireEvent.change(lvlInput, { target: { value: "30" } });
    expect(lvlInput.value).toBe("30");
  });

  it("clears dependent can_be_stored edits/errors and moved member edits on ProposalCard", async () => {
    const u8 = (value: number) => ({ kind: "u8" as const, value });
    const orderList = (...nums: number[]) => ({
      kind: "list" as const,
      value: nums.map((value) => u8(value)),
    });
    const display = {
      short_label: null,
      group: "Crew",
      member: null,
      names: null,
      picture: null,
      technical: false,
    };
    const memberField = (
      slot: number,
      suffix: string,
      short_label: string,
      member_group: string,
    ) => ({
      name: `crew_${slot}_${suffix}`,
      label: `Member ${slot + 1} ${short_label.toLowerCase()}`,
      field_type: { kind: "u8" as const },
      constraints: { min: 1, max: 50, readonly: false },
      display: { ...display, short_label, member: slot, member_group },
    });
    const crewSchema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
        groups: ["Basics", "Loadout"],
      },
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
          display: { ...display, group: null, technical: true },
        },
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: { ...display, group: null, technical: true },
        },
        memberField(0, "lvl", "Level", "Basics"),
        memberField(0, "gear", "Gear", "Loadout"),
        memberField(1, "lvl", "Level", "Basics"),
        memberField(1, "gear", "Gear", "Loadout"),
      ],
    };
    const baseFields = {
      has_gear: { kind: "bool" as const, value: false },
      crew_order: orderList(0, 1),
      crew_0_lvl: u8(10),
      crew_1_lvl: u8(15),
    };
    const avail = {
      crew_0_gear: {
        state: "can_be_stored" as const,
        reason: "Layout lacks gear slot.",
        enable_action: {
          label: "Enable gear",
          impact: "Adds a gear slot to every member.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
    };
    const staged: Record<string, unknown>[] = [];
    const client: StudioClient = {
      mode: "tauri",
      listCommands: vi.fn().mockResolvedValue([]),
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (name, params) => {
        if (name === "change_preview") {
          const edits = (params.edits as { fields: Record<string, unknown> }[])[0]?.fields ?? {};
          const upgraded = (edits.has_gear as { value?: boolean } | undefined)?.value === true;
          return {
            project_id: params.project_id,
            rev: params.rev,
            records: [
              {
                schema_id: "squads",
                entity_id: "0",
                before: {
                  record: { schema_id: "squads", id: "0", fields: baseFields },
                  names: {},
                  limits: {},
                  availability: avail,
                  outcome: null,
                },
                after: {
                  record: {
                    schema_id: "squads",
                    id: "0",
                    fields: {
                      ...baseFields,
                      ...edits,
                      ...(upgraded ? { crew_0_gear: u8(0) } : {}),
                    },
                  },
                  names: {},
                  limits: {},
                  ...(upgraded ? {} : { availability: avail }),
                  outcome: null,
                },
                notes: [],
                error: null,
              },
            ],
          };
        }
        if (name === "entity_propose") {
          staged.push(params.fields as Record<string, unknown>);
          return { id: "prop-new" };
        }
        if (name === "changes_commit") return { rev: 4 };
        return {};
      },
    };
    const proposal = makeProposal({
      patch_json: JSON.stringify({
        kind: "byte_patches",
        patches: [],
        edits: [
          {
            schema_id: "squads",
            id: "0",
            changes: {
              crew_order: orderList(0, 1, 255),
              crew_0_lvl: u8(12),
              crew_0_gear: u8(5),
            },
          },
        ],
      }),
    });

    render(
      <ProposalCard
        projectId="proj-1"
        headRev={3}
        schemas={[crewSchema]}
        proposal={proposal}
        client={client}
        nowMs={1_900_000}
      />,
    );

    // Enable gear, enter invalid value into Gear (produces error), then Undo Enable gear -> clears both.
    fireEvent.click(await screen.findByRole("button", { name: "Enable gear" }));
    const gearInput = await screen.findByRole<HTMLInputElement>("textbox", { name: "Gear" });
    fireEvent.change(gearInput, { target: { value: "99" } });
    expect(screen.getByRole<HTMLButtonElement>("button", { name: /Approve/i }).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /Undo enabling gear/i }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Enable gear" })).toBeTruthy());
    expect(screen.getByRole<HTMLButtonElement>("button", { name: /Approve/i }).disabled).toBe(
      false,
    );

    // Reorder [0, 1, 255] -> [1, 0, 255]: Order changed badge has data-source="agent", and crew_0_lvl edit is cleared.
    fireEvent.click(screen.getByRole("button", { name: /Move .*position 2\) up/i }));
    const orderBadge = screen.getByText("Order changed");
    expect(orderBadge.getAttribute("data-source")).toBe("agent");
    fireEvent.click(screen.getByRole("button", { name: /Approve/i }));
    await waitFor(() => expect(staged.length).toBe(1));
    expect(staged[0]).toEqual({ crew_order: orderList(1, 0, 255) });
  });
});
