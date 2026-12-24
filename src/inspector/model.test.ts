import { describe, expect, it } from "vitest";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import {
  type EntityRecord,
  buildChangedFields,
  buildEntityProposePayload,
  createDraft,
  parseEntityGetResponse,
  parseRecordDetail,
  parseWireField,
  resolveEditCapability,
  updateDraftField,
  validateDraft,
  validateFieldValue,
} from "./model";

const SAMPLE_SCHEMA: EntitySchema = {
  id: "actors",
  label: "Actors",
  fields: [
    {
      name: "level",
      label: "Level",
      field_type: { kind: "u8" },
      constraints: { min: 1, max: 100, readonly: false },
    },
    {
      name: "hp",
      label: "Max HP",
      field_type: { kind: "u16" },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "score",
      label: "Score",
      field_type: { kind: "u32" },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "active",
      label: "Active",
      field_type: { kind: "bool" },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "name",
      label: "Name",
      field_type: { kind: "text", max_len: 8 },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "table_ptr",
      label: "Table Pointer",
      field_type: { kind: "pointer" },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "ai_mode",
      label: "AI Mode",
      field_type: { kind: "enum", variants: ["idle", "patrol", "guard"] },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "sig",
      label: "Signature",
      field_type: { kind: "bytes", len: 3 },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "rom_id",
      label: "ROM ID",
      field_type: { kind: "u16" },
      constraints: { min: 0, max: 65535, readonly: true },
    },
  ],
};

const SAMPLE_RECORD: EntityRecord = {
  schema_id: "actors",
  id: "actor-1",
  fields: {
    level: { kind: "u8", value: 15 },
    hp: { kind: "u16", value: 320 },
    score: { kind: "u32", value: 90000 },
    active: { kind: "bool", value: true },
    name: { kind: "text", value: "ALPHA" },
    table_ptr: { kind: "pointer", value: 0x08001234 },
    ai_mode: { kind: "enum", value: "patrol" },
    sig: { kind: "bytes", value: [0x10, 0x20, 0xff] },
    rom_id: { kind: "u16", value: 7 },
  },
};

describe("inspector model", () => {
  it("parses valid entity_get responses and rejects malformed payloads", () => {
    const valid = parseEntityGetResponse({
      project_id: "proj-1",
      rev: 3,
      record: SAMPLE_RECORD,
    });
    expect(valid.ok).toBe(true);
    if (valid.ok) {
      expect(valid.value.rev).toBe(3);
      expect(valid.value.record.fields.sig).toEqual({ kind: "bytes", value: [16, 32, 255] });
    }

    expect(parseEntityGetResponse(null).ok).toBe(false);
    expect(
      parseEntityGetResponse({
        project_id: "proj-1",
        rev: -1,
        record: SAMPLE_RECORD,
      }).ok,
    ).toBe(false);
    expect(
      parseEntityGetResponse({
        project_id: "proj-1",
        rev: 0,
        record: {
          schema_id: "actors",
          id: "1",
          fields: { bad: { kind: "u8", value: 300 } },
        },
      }).ok,
    ).toBe(false);
    expect(
      parseEntityGetResponse({
        project_id: "proj-1",
        rev: 0,
        record: {
          schema_id: "actors",
          id: "1",
          fields: { bad: { kind: "bytes", value: [0, 256] } },
        },
      }).ok,
    ).toBe(false);
  });

  it("tracks dirty fields accurately and clears dirty state when reverted to baseline", () => {
    const draft0 = createDraft(SAMPLE_RECORD);
    expect(draft0.dirtyFields.size).toBe(0);

    const draft1 = updateDraftField(draft0, "level", { kind: "u8", value: 42 });
    expect([...draft1.dirtyFields]).toEqual(["level"]);

    const draft2 = updateDraftField(draft1, "sig", { kind: "bytes", value: [0x10, 0x20, 0xfe] });
    expect(draft2.dirtyFields.has("level")).toBe(true);
    expect(draft2.dirtyFields.has("sig")).toBe(true);

    const reverted = updateDraftField(draft2, "sig", { kind: "bytes", value: [0x10, 0x20, 0xff] });
    expect([...reverted.dirtyFields]).toEqual(["level"]);
  });

  it("validates all 8 field kinds, constraints, and readonly guard", () => {
    const byName = (name: string) => {
      const f = SAMPLE_SCHEMA.fields.find((item) => item.name === name);
      if (!f) throw new Error(`missing field ${name}`);
      return f;
    };

    expect(validateFieldValue(byName("level"), { kind: "u8", value: 1 })).toBeNull();
    expect(validateFieldValue(byName("level"), { kind: "u8", value: 0 })).toContain("1");
    expect(validateFieldValue(byName("level"), { kind: "u8", value: 101 })).toContain("100");
    expect(validateFieldValue(byName("hp"), { kind: "u16", value: 65536 })).not.toBeNull();
    expect(validateFieldValue(byName("score"), { kind: "u32", value: 4294967296 })).not.toBeNull();
    expect(validateFieldValue(byName("name"), { kind: "text", value: "TOOLONGNAME" })).toContain(
      "8",
    );
    expect(
      validateFieldValue(byName("ai_mode"), { kind: "enum", value: "unknown" }),
    ).not.toBeNull();
    expect(validateFieldValue(byName("table_ptr"), { kind: "pointer", value: -1 })).toBe(
      "Must be an address, such as 0x08000000",
    );
    expect(validateFieldValue(byName("sig"), { kind: "bytes", value: [1, 2] })).toContain("3");
    expect(validateFieldValue(byName("sig"), { kind: "bytes", value: [1, 2, 256] })).not.toBeNull();
    expect(
      validateFieldValue(byName("rom_id"), { kind: "u16", value: 8 }, { kind: "u16", value: 7 }),
    ).toBe("This can't be changed");
    // Schemas declare map data as 0 bytes because its size varies by map.
    const grid = { kind: "bytes", value: [1, 2, 3, 4] } as const;
    const mapData = {
      name: "grid",
      label: "Grid",
      field_type: { kind: "bytes", len: 0 },
      constraints: { min: null, max: null, readonly: true },
    } as const;
    expect(validateFieldValue(mapData, grid, grid)).toBeNull();

    const invalidDraft = updateDraftField(createDraft(SAMPLE_RECORD), "level", {
      kind: "u8",
      value: 200,
    });
    const errors = validateDraft(SAMPLE_SCHEMA, invalidDraft);
    expect(Object.keys(errors)).toEqual(["level"]);
  });

  it("reads and checks numbers below zero", () => {
    for (const [kind, min, max] of [
      ["i8", -128, 127],
      ["i16", -32768, 32767],
    ] as const) {
      const field = {
        name: "pace",
        label: "Pace",
        field_type: { kind },
        constraints: { min: null, max: null, readonly: false },
      };
      for (const value of [min, -1, 0, max])
        expect(parseWireField({ kind, value })).toEqual({ ok: true, value: { kind, value } });
      for (const value of [min - 1, max + 1, -1.5])
        expect(parseWireField({ kind, value }).ok).toBe(false);
      expect(validateFieldValue(field, { kind, value: min })).toBeNull();
      expect(validateFieldValue(field, { kind, value: min - 1 })).toBe(`Must be ${min} to ${max}`);

      const bounded = { ...field, constraints: { min: -20, max: -1, readonly: false } };
      expect(validateFieldValue(bounded, { kind, value: -20 })).toBeNull();
      expect(validateFieldValue(bounded, { kind, value: 0 })).toBe("Must be -20 to -1");
    }
    expect(parseWireField({ kind: "u8", value: -1 }).ok).toBe(false);

    const limits = { pace: { min: -20, max: -1, reason: null } };
    const detail = parseRecordDetail({ record: SAMPLE_RECORD, limits });
    expect(detail.ok && detail.value.limits).toEqual(limits);
  });

  it("builds entity_propose payload containing only modified writable fields", () => {
    let draft = createDraft(SAMPLE_RECORD);
    draft = updateDraftField(draft, "level", { kind: "u8", value: 50 });
    draft = updateDraftField(draft, "name", { kind: "text", value: "BETA" });
    draft = updateDraftField(draft, "rom_id", { kind: "u16", value: 99 });

    const fields = buildChangedFields(SAMPLE_SCHEMA, draft);
    expect(fields).toEqual({
      level: { kind: "u8", value: 50 },
      name: { kind: "text", value: "BETA" },
    });

    expect(buildEntityProposePayload("proj-1", "req-1", 3, "actors", "actor-1", fields)).toEqual({
      project_id: "proj-1",
      request_id: "req-1",
      expected_revision: 3,
      schema_id: "actors",
      entity_id: "actor-1",
      fields: {
        level: { kind: "u8", value: 50 },
        name: { kind: "text", value: "BETA" },
      },
    });
  });

  it("resolves entity_edit capability and fails closed with exact reason", () => {
    const editableCaps: readonly CapabilityDescriptor[] = [
      { kind: "entity_read", available: true, reason: null },
      { kind: "entity_edit", available: true, reason: null },
    ];
    expect(resolveEditCapability(editableCaps)).toEqual({ editable: true, reason: null });

    const layer1Caps: readonly CapabilityDescriptor[] = [
      { kind: "entity_read", available: true, reason: null },
      { kind: "entity_edit", available: false, reason: "Unverified ROM: Layer 1 read-only mode" },
    ];
    expect(resolveEditCapability(layer1Caps)).toEqual({
      editable: false,
      reason: "Unverified ROM: Layer 1 read-only mode",
    });

    // Missing entity_edit capability fails closed.
    const emptyRes = resolveEditCapability([]);
    expect(emptyRes.editable).toBe(false);
    expect(emptyRes.reason?.length).toBeGreaterThan(0);
  });
});
