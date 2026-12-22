import { describe, expect, it } from "vitest";
import type { ProposalSummary } from "../ipc/types";
import {
  buildRevertProposePayload,
  evaluateProposal,
  parseAgentFocusPayload,
  parseProposalPayload,
} from "./model";

const baseProposal = (overrides: Partial<ProposalSummary> = {}): ProposalSummary => ({
  id: "prop-1",
  project_id: "proj-1",
  request_id: "req-1",
  expected_revision: 3,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    schema_id: "rom_sections",
    entity_id: "hdr-title",
    fields: { offset: { kind: "u32", value: 192 } },
    patches: [{ offset: 160, bytes: [0xc0, 0x00, 0x00, 0x00] }],
  }),
  status: "pending",
  reject_reason: null,
  expires_at: 2_000,
  created_at: 1_700,
  ...overrides,
});

describe("parseProposalPayload", () => {
  it("parses byte_patches with entity field diff metadata", () => {
    const res = parseProposalPayload(baseProposal().patch_json);
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value.kind).toBe("entity_fields");
    if (res.value.kind !== "entity_fields") return;
    expect(res.value.schemaId).toBe("rom_sections");
    expect(res.value.entityId).toBe("hdr-title");
    expect(res.value.fields.offset).toEqual({ kind: "u32", value: 192 });
    expect(res.value.totalBytes).toBe(4);
  });

  it("parses raw byte_patches without entity metadata", () => {
    const res = parseProposalPayload(
      JSON.stringify({
        kind: "byte_patches",
        patches: [
          { offset: 16, bytes: [1, 2] },
          { offset: 32, bytes: [3, 4, 5] },
        ],
      }),
    );
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value).toEqual({
      kind: "byte_patches",
      patchCount: 2,
      totalBytes: 5,
    });
  });

  it("parses replace_rom with bounded summary fields", () => {
    const res = parseProposalPayload(
      JSON.stringify({
        kind: "replace_rom",
        blob_sha256: "a".repeat(64),
        source_rev: 2,
        changed_bytes: 1024,
        capabilities_lost: ["entity_edit", "map_view"],
      }),
    );
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value).toEqual({
      kind: "replace_rom",
      blobSha256: "a".repeat(64),
      sourceRev: 2,
      changedBytes: 1024,
      capabilitiesLost: ["entity_edit", "map_view"],
    });
  });

  it("parses revert_to_revision", () => {
    const res = parseProposalPayload(
      JSON.stringify({ kind: "revert_to_revision", target_revision: 1 }),
    );
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value).toEqual({ kind: "revert_to_revision", targetRevision: 1 });
  });

  it("parses checkpoint_pin and checkpoint_rewind and marks them eligible for approval", () => {
    const pinJson = JSON.stringify({ kind: "checkpoint_pin", rev: 2, label: "Pre-boss" });
    expect(parseProposalPayload(pinJson)).toEqual({
      ok: true,
      value: { kind: "checkpoint_pin", rev: 2, label: "Pre-boss" },
    });
    expect(evaluateProposal(baseProposal({ patch_json: pinJson }), 3, 1_900_000).eligible).toBe(
      true,
    );

    const rewindJson = JSON.stringify({ kind: "checkpoint_rewind", checkpoint_id: "chk-abc123" });
    expect(parseProposalPayload(rewindJson)).toEqual({
      ok: true,
      value: { kind: "checkpoint_rewind", checkpointId: "chk-abc123" },
    });
    expect(evaluateProposal(baseProposal({ patch_json: rewindJson }), 3, 1_900_000).eligible).toBe(
      true,
    );

    expect(
      parseProposalPayload(JSON.stringify({ kind: "checkpoint_pin", rev: -1, label: "x" })).ok,
    ).toBe(false);
    expect(
      parseProposalPayload(JSON.stringify({ kind: "checkpoint_pin", rev: 0, label: " " })).ok,
    ).toBe(false);
    expect(
      parseProposalPayload(JSON.stringify({ kind: "checkpoint_rewind", checkpoint_id: "" })).ok,
    ).toBe(false);
  });

  it.each([
    ["no summary", {}],
    ["no lost capabilities", { changed_bytes: 1024 }],
    ["no changed byte count", { capabilities_lost: [] }],
    ["malformed capabilities", { changed_bytes: 1024, capabilities_lost: [7] }],
  ])("refuses a replace_rom whose impact is unknown: %s", (_, summary) => {
    const patch_json = JSON.stringify({
      kind: "replace_rom",
      blob_sha256: "a".repeat(64),
      source_rev: 2,
      ...summary,
    });
    const res = evaluateProposal(baseProposal({ patch_json }), 3, 1_900_000);
    expect(res.reason).toBe("invalid");
  });

  it("fails closed on malformed JSON or unknown kind", () => {
    expect(parseProposalPayload("not-json").ok).toBe(false);
    expect(parseProposalPayload(JSON.stringify({ kind: "unknown_op" })).ok).toBe(false);
  });
});

describe("evaluateProposal", () => {
  it("accepts pending, unexpired proposal matching head_rev", () => {
    const res = evaluateProposal(baseProposal(), 3, 1_900_000);
    expect(res).toEqual({ eligible: true, reason: null, label: "Waiting for you" });
  });

  it("rejects already-consumed proposals", () => {
    const res = evaluateProposal(baseProposal({ status: "committed" }), 3, 1_900_000);
    expect(res.eligible).toBe(false);
    expect(res.reason).toBe("consumed");
  });

  it("rejects expired proposals", () => {
    const res = evaluateProposal(baseProposal({ expires_at: 1_800 }), 3, 1_800_000);
    expect(res.eligible).toBe(false);
    expect(res.reason).toBe("expired");
  });

  it("rejects stale-revision proposals", () => {
    const res = evaluateProposal(baseProposal({ expected_revision: 2 }), 3, 1_900_000);
    expect(res.eligible).toBe(false);
    expect(res.reason).toBe("stale");
    expect(res.label).toContain("v2");
    expect(res.label).toContain("v3");
  });

  it("rejects proposals with unreadable patch_json", () => {
    const res = evaluateProposal(baseProposal({ patch_json: "{" }), 3, 1_900_000);
    expect(res.eligible).toBe(false);
    expect(res.reason).toBe("invalid");
  });
});

describe("parseAgentFocusPayload", () => {
  it("parses valid agent.focus payload", () => {
    const res = parseAgentFocusPayload(
      { entity_type: "rom_sections", entity_id: "hdr-title", summary: "Inspecting title block" },
      7,
      12345,
    );
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.value).toEqual({
      schemaId: "rom_sections",
      entityId: "hdr-title",
      summary: "Inspecting title block",
      seq: 7,
      timestampMs: 12345,
    });
  });

  it("rejects missing or blank identifiers", () => {
    expect(parseAgentFocusPayload({ entity_type: "", entity_id: "a", summary: "" }, 1, 0).ok).toBe(
      false,
    );
    expect(parseAgentFocusPayload(null, 1, 0).ok).toBe(false);
  });
});

describe("buildRevertProposePayload", () => {
  it("builds exact changes_revert_propose parameters", () => {
    expect(buildRevertProposePayload("proj-1", "req-9", 2, 5)).toEqual({
      id: "prop-revert-req-9",
      project_id: "proj-1",
      request_id: "req-9",
      target_revision: 2,
      expected_revision: 5,
    });
  });
});
