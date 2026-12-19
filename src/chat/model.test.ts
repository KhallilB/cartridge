import { describe, expect, it } from "vitest";
import type { ProposalSummary, StudioEvent } from "../ipc/types";
import { buildChatTimeline } from "./model";

const ev = (seq: number, kind: string, payload: unknown): StudioEvent => ({
  seq,
  project_id: "proj-1",
  kind,
  payload,
  timestamp_ms: 1000 + seq,
});

const PROP: ProposalSummary = {
  id: "prop-1",
  project_id: "proj-1",
  request_id: "req-1",
  expected_revision: 1,
  patch_json: "{}",
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 1,
};

describe("buildChatTimeline", () => {
  it("merges streaming agent.message deltas and updates tool status by call_id", () => {
    const items = buildChatTimeline(
      [
        ev(1, "agent.message", { turn_id: "t1", delta: "Hel", done: false }),
        ev(2, "agent.tool_call", {
          turn_id: "t1",
          call_id: "c1",
          tool: "entity_get",
          status: "started",
        }),
        ev(3, "agent.message", { turn_id: "t1", delta: "lo", done: true }),
        ev(4, "agent.tool_call", {
          turn_id: "t1",
          call_id: "c1",
          tool: "entity_get",
          status: "completed",
        }),
      ],
      [],
    );

    expect(items).toEqual([
      { kind: "assistant", id: "msg-t1", text: "Hello", done: true },
      { kind: "tool", id: "tool-c1", tool: "entity_get", status: "completed", message: null },
    ]);
  });

  it("pairs proposal.created with live proposal summary and parses checkpoints", () => {
    const items = buildChatTimeline(
      [
        ev(1, "proposal.created", { proposal_id: "prop-1" }),
        ev(2, "revision.committed", { rev: 2 }),
        ev(3, "checkpoint.pinned", {
          id: "chk-1",
          project_id: "proj-1",
          rev: 2,
          label: "Safe",
          kind: "manual",
          summary: "",
          blob_sha256: "ab".repeat(32),
          created_at: 10,
        }),
      ],
      [PROP],
    );

    expect(items[0]).toEqual({
      kind: "proposal",
      id: "prop-prop-1",
      proposalId: "prop-1",
      proposal: PROP,
    });
    expect(items[1]).toEqual({ kind: "revision", id: "rev-2-2", rev: 2 });
    expect(items[2]?.kind).toBe("checkpoint");
  });
});
