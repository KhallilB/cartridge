import { describe, expect, it } from "vitest";
import type { ProposalSummary } from "../ipc/types";
import {
  KEPT_OLDER,
  buildRevertProposePayload,
  evaluateProposal,
<<<<<<< HEAD
  heldOver,
  holdOn,
  newestOf,
=======
  formatFieldValue,
>>>>>>> khallil/pr4-screens
  parseAgentFocusPayload,
  parseProposalPayload,
  wasHeld,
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
  it("reads one record's edits stored the old way", () => {
    expect(parseProposalPayload(baseProposal().patch_json)).toEqual({
      ok: true,
      value: {
        kind: "record_edits",
        edits: [
          {
            schemaId: "rom_sections",
            entityId: "hdr-title",
            fields: { offset: { kind: "u32", value: 192 } },
          },
        ],
        patches: [{ offset: 160, bytes: [0xc0, 0x00, 0x00, 0x00] }],
      },
    });
  });

  const PATCHES = '"patches":[{"offset":16,"bytes":[1,2]},{"offset":32,"bytes":[3,4,5]}]';
  const PATCH_LIST = JSON.parse(`{${PATCHES}}`).patches;

  it("reads several records' edits", () => {
    const stored = `{"kind":"byte_patches",${PATCHES},"edits":[{"schema_id":"enemies","id":"7","changes":{"level":{"kind":"u8","value":12},"name":{"kind":"text","value":"Moss"}}},{"schema_id":"rooms","id":"0:1","changes":{"lit":{"kind":"bool","value":true}}}]}`;
    expect(parseProposalPayload(stored)).toEqual({
      ok: true,
      value: {
        kind: "record_edits",
        edits: [
          {
            schemaId: "enemies",
            entityId: "7",
            fields: { level: { kind: "u8", value: 12 }, name: { kind: "text", value: "Moss" } },
          },
          { schemaId: "rooms", entityId: "0:1", fields: { lit: { kind: "bool", value: true } } },
        ],
        patches: PATCH_LIST,
      },
    });
  });

  it("still opens a suggestion stored without record detail", () => {
    expect(parseProposalPayload(`{"kind":"byte_patches",${PATCHES}}`)).toEqual({
      ok: true,
      value: { kind: "byte_patches", patches: PATCH_LIST, description: null, damagedDetail: false },
    });
  });

  it("reads what the agent says it changes", () => {
    const parts =
      '[{"name":"Lives","number":true,"can_be_negative":false},{"name":"Door","number":false,"can_be_negative":false}]';
    const patch_json = `{"kind":"byte_patches",${PATCHES},"what_changes":"You start with 5 lives.","parts":${parts}}`;
    expect(parseProposalPayload(patch_json)).toEqual({
      ok: true,
      value: {
        kind: "byte_patches",
        patches: PATCH_LIST,
        description: {
          whatChanges: "You start with 5 lives.",
          parts: [
            { name: "Lives", number: true, canBeNegative: false },
            { name: "Door", number: false, canBeNegative: false },
          ],
        },
        damagedDetail: false,
      },
    });
  });

  it("still opens a suggestion with words nobody can see", () => {
    const read = (what_changes: unknown, name: unknown) => {
      const part = { name, number: false, can_be_negative: false };
      const words = JSON.stringify({ what_changes, parts: [part, part] }).slice(1);
      return parseProposalPayload(`{"kind":"byte_patches",${PATCHES},${words}`);
    };
    const part = { name: "Unnamed part", number: false, canBeNegative: false };
    for (const unseen of ["\u{200B}", "\u{3164}", "\u{FEFF}"])
      expect(read(unseen, unseen)).toMatchObject({
        ok: true,
        value: {
          kind: "byte_patches",
          description: { whatChanges: null, parts: [part, part] },
          damagedDetail: false,
        },
      });
    const kept = read("\u{FEFF}Lives", "\u{202E}Door");
    expect(kept).toMatchObject({ value: { description: { whatChanges: "\u{FEFF}Lives" } } });
    expect(kept).toMatchObject({
      value: { description: { parts: [{ name: "\u{202E}Door" }, {}] } },
    });
  });

  it.each([
    ["not a list", '{"0":1}'],
    ["empty", "[]"],
    ["a record with no id", '[{"schema_id":"enemies","changes":{"hp":{"kind":"u8","value":1}}}]'],
    ["no changes", '[{"schema_id":"enemies","id":"7"}]'],
    ["an empty change", '[{"schema_id":"enemies","id":"7","changes":{}}]'],
    [
      "one unreadable value among good ones",
      '[{"schema_id":"enemies","id":"7","changes":{"hp":{"kind":"u8","value":1}}},{"schema_id":"enemies","id":"8","changes":{"hp":{"kind":"u8","value":900}}}]',
    ],
  ])("shows the bytes but refuses approval when the record detail is damaged: %s", (_, edits) => {
    const patch_json = `{"kind":"byte_patches",${PATCHES},"edits":${edits}}`;
    expect(parseProposalPayload(patch_json)).toEqual({
      ok: true,
      value: { kind: "byte_patches", patches: PATCH_LIST, description: null, damagedDetail: true },
    });
    const damagedFields = `{"kind":"byte_patches",${PATCHES},"schema_id":"enemies","entity_id":"7","fields":{"hp":1}}`;
    const judge = (json: string) =>
      evaluateProposal(baseProposal({ patch_json: json }), 3, 1_900_000);
    expect(judge(patch_json)).toMatchObject({ eligible: false, reason: "invalid" });
    expect(judge(patch_json)).toEqual(judge(damagedFields));
  });

  it.each(["7", '"hp"', "[]", "{}", "false"])(
    "shows the bytes but refuses approval when one record's fields are %s",
    (fields) => {
      const patch_json = `{"kind":"byte_patches",${PATCHES},"schema_id":"enemies","entity_id":"7","fields":${fields}}`;
      expect(parseProposalPayload(patch_json)).toMatchObject({
        ok: true,
        value: { kind: "byte_patches", damagedDetail: true },
      });
      expect(evaluateProposal(baseProposal({ patch_json }), 3, 1_900_000)).toMatchObject({
        eligible: false,
        reason: "invalid",
      });
    },
  );

  it.each([
    ["one record's fields", '{"hp":1}', '{"hp":{"kind":"u8","value":1}}'],
    ["the list of edits", '{"hp":{"kind":"u8","value":1}}', '{"hp":1}'],
  ])("refuses approval when only %s are damaged and both are there", (_, fields, changes) => {
    const patch_json = `{"kind":"byte_patches",${PATCHES},"schema_id":"enemies","entity_id":"7","fields":${fields},"edits":[{"schema_id":"enemies","id":"7","changes":${changes}}]}`;
    expect(parseProposalPayload(patch_json)).toEqual({
      ok: true,
      value: { kind: "byte_patches", patches: PATCH_LIST, description: null, damagedDetail: true },
    });
    expect(evaluateProposal(baseProposal({ patch_json }), 3, 1_900_000)).toMatchObject({
      eligible: false,
      reason: "invalid",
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
      square: null,
      seq: 7,
      timestampMs: 12345,
    });
  });

  it("reads a square, and leaves out half of one or one that can't be", () => {
    const squareOf = (more: object) => {
      const focus = { entity_type: "halls", entity_id: "7", summary: "", ...more };
      const res = parseAgentFocusPayload(focus, 1, 0);
      return res.ok && res.value.square;
    };
    expect(squareOf({ x: 0, y: 11 })).toEqual({ x: 0, y: 11 });
    for (const half of [{ x: 3 }, { y: 3 }, { x: 3, y: null }, { x: -1, y: 2 }, { x: "3", y: 2 }])
      expect(squareOf(half)).toBeNull();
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

describe("newestOf", () => {
  const replaced = (id: string, by: string) =>
    baseProposal({ id, status: "rejected", reject_reason: `replaced_by:${by}` });

  it("follows each replacement to the last one", () => {
    const all = [replaced("a", "b"), replaced("b", "c"), baseProposal({ id: "c" })];
    expect(["a", "b", "c", "gone"].map((id) => newestOf(id, all))).toEqual(["c", "c", "c", "gone"]);
  });

  it("stops at one it doesn't know, and at one it has passed", () => {
    expect(newestOf("a", [replaced("a", "b")])).toBe("a");
    expect(newestOf("a", [replaced("a", "b"), replaced("b", "a")])).toBe("b");
  });

  it("says which newer one waits beside a suggestion someone holds on to", () => {
    const older = replaced("a", "b");
    expect(evaluateProposal(holdOn(older, "c"), 3, 1_900_000).eligible).toBe(true);
    expect([older, holdOn(older, "c"), holdOn(older, null)].map(heldOver)).toEqual([null, "c", ""]);
  });

  it("knows an older suggestion was approved from its committed edit even if the newer was rejected", () => {
    const older = replaced("a", "b");
    const newer = baseProposal({ id: "b", status: "rejected", reject_reason: "No" });
    const staged = baseProposal({
      id: "own-1",
      request_id: `edit-1766480000000-1${KEPT_OLDER}a`,
      status: "committed",
    });
    expect(wasHeld(older, [older, newer])).toBe(false);
    expect(wasHeld(older, [older, newer, staged])).toBe(true);
    expect(wasHeld(older, [older, newer, { ...staged, status: "pending" }])).toBe(false);
  });
});

describe("formatFieldValue for new kinds", () => {
  it("formats ScaledInt, Bitset, and List values cleanly", () => {
    expect(formatFieldValue({ kind: "scaled_int", value: { display: 24, raw: 198 } })).toBe("24");
    expect(formatFieldValue({ kind: "scaled_int", value: { display: null, raw: 300 } })).toBe(
      "300 (raw)",
    );
    expect(formatFieldValue({ kind: "bitset", value: 0b101 })).toBe("0x5");
    expect(
      formatFieldValue({
        kind: "list",
        value: [
          { kind: "u16", value: 10 },
          { kind: "u16", value: 22 },
        ],
      }),
    ).toBe("10, 22");
    expect(formatFieldValue({ kind: "list", value: [] })).toBe("None");
  });
});
