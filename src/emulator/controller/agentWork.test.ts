import { describe, expect, it } from "vitest";
import { APPROVED_WITH_EDITS } from "../../approvals/versionActions";
import type { ProposalSummary, StudioEvent } from "../../ipc/types";
import { NO_WORK, type Work, followSuggestions, recordsRead } from "./agentWork";

const events = (...list: readonly (readonly [string, unknown])[]): StudioEvent[] =>
  list.map(([kind, payload], i) => ({
    seq: i + 1,
    project_id: "p1",
    kind,
    payload,
    timestamp_ms: 0,
  }));

const suggestion = (id: string, more: Partial<ProposalSummary> = {}): ProposalSummary => ({
  id,
  project_id: "p1",
  request_id: `req-${id}`,
  expected_revision: 3,
  patch_json: JSON.stringify({ kind: "revert_to_revision", target_revision: 1 }),
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 0,
  ...more,
});

const prompt = ["agent.prompt", { turn_id: "t1", text: "Look around" }] as const;
const record = (id: string) => ({ schema_id: "enemies", id, fields: {} });
const read = (id: string, status = "completed") =>
  [
    "agent.tool_call",
    { turn_id: "t1", tool: "entity_get", status, result: { record: record(id) } },
  ] as const;
const suggested = (id: string) => ["proposal.created", { id }] as const;
const readMany = (...ids: string[]) =>
  [
    "agent.tool_call",
    {
      turn_id: "t1",
      tool: "entity_get_batch",
      status: "completed",
      result: { records: ids.map(record) },
    },
  ] as const;

describe("records the agent has read", () => {
  it.each([
    ["nothing before it has read one", [prompt, read("0", "started"), read("0", "error")], 0],
    ["each record once", [prompt, read("0"), read("1"), read("0")], 2],
    ["every record in a batch", [prompt, readMany("0", "1", "2"), read("2")], 3],
    [
      "no searches",
      [
        prompt,
        ["agent.tool_call", { tool: "entity_search", status: "completed", result: { items: [1] } }],
      ],
      0,
    ],
    ["only this turn", [read("0"), prompt, read("1")], 1],
    [
      "on while it writes",
      [prompt, read("0"), ["agent.message", { turn_id: "t1", delta: "Hm", done: false }]],
      1,
    ],
    [
      "nothing once it has answered",
      [prompt, read("0"), ["agent.message", { content: "Ok", done: true }]],
      0,
    ],
    [
      "nothing once it is stopped",
      [prompt, read("0"), ["agent.error", { code: "TURN_CANCELLED" }]],
      0,
    ],
    ["afresh after a suggestion", [prompt, read("0"), suggested("a"), read("1")], 1],
    ["on when the player saves an edit of their own", [prompt, read("0"), suggested("mine")], 1],
    ["on until the suggestion has loaded", [prompt, read("0"), suggested("not loaded")], 1],
  ] as const)("counts %s", (_, list, count) => {
    const own = suggestion("mine", { request_id: "edit-1760000000000-1" });
    expect(recordsRead(events(...list), [suggestion("a"), own])).toBe(count);
  });
});

const follow = (...steps: readonly Partial<Work>[]) =>
  steps.reduce(
    (story, step) =>
      followSuggestions(story, { projectId: "p1", headRev: 3, proposals: [], ...step }),
    NO_WORK,
  );

describe("suggestions on offer", () => {
  it("offers only what the player could approve now, and never the player's own edits", () => {
    const { offered } = follow({
      proposals: [
        suggestion("a"),
        suggestion("old", { expected_revision: 2 }),
        suggestion("done", { status: "committed" }),
        suggestion("mine", { request_id: "undo-1760000000000-1" }),
      ],
    });
    expect(offered).toEqual(["a"]);
  });

  it.each([
    ["approved", { status: "committed" }, 1],
    [
      "approved with the player's edits",
      { status: "rejected", reject_reason: APPROVED_WITH_EDITS },
      1,
    ],
    ["rejected", { status: "rejected", reject_reason: "Rejected by user" }, 0],
  ] as const)("takes in a suggestion only when it is approved: %s", (_, outcome, taken) => {
    const story = follow(
      { proposals: [suggestion("a")] },
      { headRev: 4, proposals: [suggestion("a", outcome)] },
    );
    expect(story).toMatchObject({ offered: [], taken });
    if (taken) expect(story.revBefore).toBe(3);
  });

  it("takes in an edited approval even if the edit is saved a moment before the original closes", () => {
    const story = follow(
      { proposals: [suggestion("a")] },
      { headRev: 4, proposals: [suggestion("a")] },
      {
        headRev: 4,
        proposals: [suggestion("a", { status: "rejected", reject_reason: APPROVED_WITH_EDITS })],
      },
    );
    expect(story.taken).toBe(1);
  });

  it("does not take in the suggestion on offer when the player saves something else", () => {
    const own = suggestion("mine", { request_id: "edit-1760000000000-1", status: "committed" });
    const story = follow(
      { proposals: [suggestion("a")] },
      { headRev: 4, proposals: [suggestion("a"), own] },
    );
    expect(story).toMatchObject({ offered: [], taken: 0 });
  });

  it("does not replay what was approved in another project", () => {
    const story = follow(
      { proposals: [suggestion("a")] },
      { projectId: "p2", headRev: 9, proposals: [suggestion("a", { status: "committed" })] },
    );
    expect(story.taken).toBe(0);
  });

  it("stays the same object while nothing changes, so the pane can compare it", () => {
    const work = { projectId: "p1", headRev: 3, proposals: [suggestion("a")] };
    const story = followSuggestions(NO_WORK, work);
    expect(followSuggestions(story, { ...work, proposals: [suggestion("a")] })).toBe(story);
  });
});
