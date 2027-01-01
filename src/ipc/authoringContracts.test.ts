import { describe, expect, it, vi } from "vitest";
import { createTauriStudioClient } from "./client";
import {
  parseAuthoringReconcileResponse,
  parseEntitySchemasResponse,
  parseErrorPayload,
  parseProjectSnapshot,
} from "./contracts";

/** As `serde_json` writes `AuthoringDiagnostic`: empty options are null, never missing. */
const DIAGNOSTIC = {
  code: "FIELD_OUT_OF_RANGE",
  severity: "error",
  resource_ref: "New lamp",
  field_path: "/fields/glow",
  message: "glow value 99 exceeds maximum 63",
  constraints: { max: "63", actual: "99" },
  suggested_fix: "Set glow to a value between 0 and 63.",
};
const BARE = {
  code: "ROM_RECOGNITION_LOST",
  severity: "warning",
  resource_ref: null,
  field_path: null,
  message: "The game would no longer be known",
  constraints: {},
  suggested_fix: null,
};
const PROPOSAL = {
  id: "prop-2-p1-edit-1-1",
  project_id: "p1",
  request_id: "edit-1-1",
  expected_revision: 4,
  patch_json: '{"kind":"byte_patches","patches":[{"offset":1,"bytes":[2]}],"what_changes":"x"}',
  status: "pending",
  reject_reason: null,
  expires_at: 9,
  created_at: 1,
};
/** `AuthoringReconcileResponse`: a dry run has no `proposal` key at all. */
const DRY_RUN = {
  project_id: "p1",
  rev: 4,
  mode: "dry_run",
  ok: false,
  resolved_order: ["New lamp"],
  resolved_refs: {},
  planned_operations: [],
  patch_count: 0,
  bytes_changed: 0,
  diagnostics: [DIAGNOSTIC, BARE],
};
const PROPOSED = {
  ...DRY_RUN,
  mode: "propose",
  ok: true,
  resolved_refs: { "New lamp": "lamps:7" },
  planned_operations: [
    {
      resource_ref: "New lamp",
      kind: "entity",
      schema_id: "lamps",
      resolved_op: "create",
      resolved_id: "lamps:7",
      patch_count: 1,
      bytes_changed: 1,
    },
  ],
  patch_count: 1,
  bytes_changed: 1,
  diagnostics: [],
  proposal: PROPOSAL,
};

describe("authoring shapes from the runtime", () => {
  it("reads a dry run that found problems", () => {
    expect(parseAuthoringReconcileResponse(DRY_RUN)).toEqual({ ok: true, value: DRY_RUN });
  });

  it("reads a suggestion it made", () => {
    expect(parseAuthoringReconcileResponse(PROPOSED)).toEqual({ ok: true, value: PROPOSED });
  });

  it.each([
    ["an unknown severity", { ...DRY_RUN, diagnostics: [{ ...DIAGNOSTIC, severity: "fatal" }] }],
    ["constraints that aren't text", { ...DRY_RUN, diagnostics: [{ ...BARE, constraints: [] }] }],
    ["an unknown mode", { ...DRY_RUN, mode: "commit" }],
    ["no answer on whether it is ok", { ...DRY_RUN, ok: undefined }],
    ["a damaged suggestion", { ...PROPOSED, proposal: { id: "x" } }],
  ])("refuses %s", (_, raw) => {
    expect(parseAuthoringReconcileResponse(raw).ok).toBe(false);
  });

  it("keeps the diagnostics of a refused suggestion through the desktop client", async () => {
    const refusal = { code: "INVALID_PARAMS", message: "It failed", diagnostics: [DIAGNOSTIC] };
    const invoke = vi.fn().mockRejectedValue(refusal);
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} });
    await expect(client.invokeCommand("authoring_reconcile", {})).rejects.toEqual(refusal);
    // Every other error leaves the key out.
    expect(parseErrorPayload({ code: "NOT_FOUND", message: "Gone" })).toEqual({
      code: "NOT_FOUND",
      message: "Gone",
    });
  });

  it("reads what a kind of record allows, and nothing from an older runtime", () => {
    const lamp = { id: "lamps", label: "Lamps", fields: [] };
    const answer = (schema: unknown) =>
      parseEntitySchemasResponse({ project_id: "p1", rev: 0, profile_id: "x", schemas: [schema] });
    const authored = {
      ...lamp,
      operations: ["read", "update", "create", "delete"],
      creation_template: { glow: { kind: "u8", value: 1 } },
    };
    expect(answer(authored)).toMatchObject({ value: { schemas: [authored] } });
    expect(answer({ ...lamp, operations: ["read"], creation_template: null })).toMatchObject({
      ok: true,
      value: { schemas: [{ operations: ["read"], creation_template: null }] },
    });
    expect(answer(lamp)).toMatchObject({ ok: true, value: { schemas: [lamp] } });
    expect(answer({ ...lamp, operations: ["rename"] }).ok).toBe(false);
    expect(answer({ ...lamp, creation_template: { glow: 1 } }).ok).toBe(false);
  });

  it("opens a project whose game lists every capability", () => {
    // `CapabilityKind` in `sdk/schema.rs`. One unknown name would keep the project from opening.
    const kinds = [
      "hex_inspect",
      "byte_diff",
      "entity_read",
      "entity_edit",
      "entity_create",
      "entity_delete",
      "script_edit",
      "asset_import",
      "map_view",
      "map_author",
      "patch_export",
      "playtest",
      "source_build",
    ];
    const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
    const snapshot = {
      project: { id: "p1", title: "T", base_blob_sha256: "0", head_rev: 0, created_at: 0 },
      header: {
        platform_id: "gba",
        title: "T",
        game_code: "TEST",
        maker_code: "00",
        version: 0,
        header_checksum_valid: true,
        rom_size: 1,
        sha256: "0",
      },
      head_blob_sha256: "0",
      capabilities,
    };
    expect(parseProjectSnapshot(snapshot)).toMatchObject({ ok: true, value: { capabilities } });
  });
});
