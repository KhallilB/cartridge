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
        ev(2, "agent.message", { turn_id: "t1", delta: "lo", done: true }),
        ev(3, "agent.tool_call", {
          turn_id: "t1",
          call_id: "c1",
          tool: "entity_get",
          status: "started",
        }),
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
      { kind: "assistant", id: "msg-t1-1", text: "Hello", done: true },
      { kind: "tool", id: "tool-3", tool: "entity_get", status: "completed", message: null },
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

  it("shows each prompt ahead of the reply it got", () => {
    const items = buildChatTimeline(
      [
        ev(1, "agent.prompt", { turn_id: "t1", text: "Raise HP" }),
        ev(2, "agent.message", { turn_id: "t1", content: "To 40?", done: true }),
        ev(3, "agent.prompt", { turn_id: "t2", text: "yes, but make it 50" }),
      ],
      [],
    );
    expect(items).toEqual([
      { kind: "prompt", id: "prompt-t1", text: "Raise HP" },
      { kind: "assistant", id: "msg-t1-2", text: "To 40?", done: true },
      { kind: "prompt", id: "prompt-t2", text: "yes, but make it 50" },
    ]);
  });

  it("drops the conversation when the chat is cleared, but keeps project history", () => {
    const items = buildChatTimeline(
      [
        ev(1, "agent.prompt", { turn_id: "t1", text: "Raise HP" }),
        ev(2, "agent.tool_call", { turn_id: "t1", call_id: "c", tool: "x", status: "started" }),
        ev(3, "proposal.created", { proposal_id: "prop-1" }),
        ev(4, "revision.committed", { rev: 2 }),
        ev(5, "agent.chat_cleared", {}),
        ev(6, "agent.message", { turn_id: "t1", delta: "late", done: false }),
        ev(7, "agent.error", { turn_id: "t1", code: "TURN_CANCELLED", message: "cancelled" }),
        ev(8, "agent.prompt", { turn_id: "t2", text: "Hi" }),
      ],
      [PROP],
    );
    expect(items.map((i) => i.id)).toEqual(["prop-prop-1", "rev-2-4", "prompt-t2"]);
  });

  it("shows a stopped turn as stopped, not as a failure", () => {
    const items = buildChatTimeline(
      [
        ev(1, "agent.prompt", { turn_id: "t1", text: "Go" }),
        ev(2, "agent.tool_call", { turn_id: "t1", call_id: "c", tool: "x", status: "started" }),
        ev(3, "agent.error", { turn_id: "t1", code: "TURN_CANCELLED", message: "cancelled" }),
      ],
      [],
    );
    expect(items.slice(1)).toEqual([
      { kind: "tool", id: "tool-2", tool: "x", status: "stopped", message: null },
      { kind: "stopped", id: "stop-3" },
    ]);
  });

  it("preserves assistant prose segments across tool rounds and separates reused call_ids", () => {
    const items = buildChatTimeline(
      [
        ev(1, "agent.message", { turn_id: "t1", delta: "First ", done: false }),
        ev(2, "agent.tool_call", {
          turn_id: "t1",
          call_id: "gemini_0",
          tool: "entity_get",
          status: "started",
        }),
        ev(3, "agent.tool_call", {
          turn_id: "t1",
          call_id: "gemini_0",
          tool: "entity_get",
          status: "completed",
        }),
        ev(4, "agent.message", { turn_id: "t1", delta: "Second.", done: false }),
        ev(5, "agent.tool_call", {
          turn_id: "t1",
          call_id: "gemini_0",
          tool: "entity_search",
          status: "started",
        }),
        ev(6, "agent.tool_call", {
          turn_id: "t1",
          call_id: "gemini_0",
          tool: "entity_search",
          status: "error",
          message: "boom",
        }),
        ev(7, "agent.message", { turn_id: "t1", content: "Final.", done: true }),
      ],
      [],
    );

    expect(items.map((i) => i.kind)).toEqual([
      "assistant",
      "tool",
      "assistant",
      "tool",
      "assistant",
    ]);
    expect(items[0]).toMatchObject({ kind: "assistant", text: "First ", done: true });
    expect(items[1]).toMatchObject({ kind: "tool", tool: "entity_get", status: "completed" });
    expect(items[2]).toMatchObject({ kind: "assistant", text: "Second.", done: true });
    expect(items[3]).toMatchObject({
      kind: "tool",
      tool: "entity_search",
      status: "error",
      message: "boom",
    });
    expect(items[4]).toMatchObject({ kind: "assistant", text: "Final.", done: true });
  });

  it("finalizes active assistant and open tool items for a failed turn without touching other turns", () => {
    const items = buildChatTimeline(
      [
        ev(1, "agent.message", { turn_id: "t1", delta: "Working", done: false }),
        ev(2, "agent.tool_call", {
          turn_id: "t1",
          call_id: "c1",
          tool: "entity_get",
          status: "started",
        }),
        ev(3, "agent.tool_call", {
          turn_id: "t2",
          call_id: "c2",
          tool: "entity_search",
          status: "started",
        }),
        ev(4, "agent.message", { turn_id: "t2", delta: "Other", done: false }),
        ev(5, "agent.error", { turn_id: "t1", code: "PROVIDER_ERROR", message: "Overloaded" }),
      ],
      [],
    );

    expect(items[0]).toMatchObject({ kind: "assistant", text: "Working", done: true });
    expect(items[1]).toMatchObject({
      kind: "tool",
      tool: "entity_get",
      status: "error",
      message: "Overloaded",
    });
    expect(items[2]).toMatchObject({ kind: "tool", tool: "entity_search", status: "started" });
    expect(items[3]).toMatchObject({ kind: "assistant", text: "Other", done: false });
    expect(items[4]).toMatchObject({
      kind: "error",
      code: "PROVIDER_ERROR",
      message: "Overloaded",
    });
  });
});
