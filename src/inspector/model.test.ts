import { describe, expect, it } from "vitest";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import {
  type EntityRecord,
  buildChangedFields,
  buildEntityProposePayload,
  cleanMemberEditsOnOrderChange,
  createDraft,
  dependentFieldsToClear,
  fieldValuesEqual,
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

  it("parses and validates I32, ScaledInt, Bitset, List (depth cap 1), and availability/derived", () => {
    // I32 bounds
    expect(parseWireField({ kind: "i32", value: -2147483648 }).ok).toBe(true);
    expect(parseWireField({ kind: "i32", value: 2147483647 }).ok).toBe(true);
    expect(parseWireField({ kind: "i32", value: 2147483648 }).ok).toBe(false);

    // ScaledInt wire parsing refuses {} and unknown fields
    expect(parseWireField({ kind: "scaled_int", value: {} }).ok).toBe(false);
    expect(parseWireField({ kind: "scaled_int", value: { display: 12, extra: 1 } }).ok).toBe(false);
    expect(parseWireField({ kind: "scaled_int", value: { display: 12 } })).toEqual({
      ok: true,
      value: { kind: "scaled_int", value: { display: 12 } },
    });
    expect(parseWireField({ kind: "scaled_int", value: { display: null, raw: 300 } })).toEqual({
      ok: true,
      value: { kind: "scaled_int", value: { display: null, raw: 300 } },
    });

    // Bitset and List wire parsing (rejecting nested list)
    expect(parseWireField({ kind: "bitset", value: 0b101 })).toEqual({
      ok: true,
      value: { kind: "bitset", value: 5 },
    });
    expect(parseWireField({ kind: "bitset", value: -1 }).ok).toBe(false);
    expect(
      parseWireField({
        kind: "list",
        value: [
          { kind: "u16", value: 10 },
          { kind: "u16", value: 20 },
        ],
      }).ok,
    ).toBe(true);
    expect(
      parseWireField({
        kind: "list",
        value: [{ kind: "list", value: [{ kind: "u8", value: 1 }] }],
      }).ok,
    ).toBe(false);

    // fieldValuesEqual: ScaledInt display-only no-op equivalence
    expect(
      fieldValuesEqual(
        { kind: "scaled_int", value: { display: 12, raw: 100 } },
        { kind: "scaled_int", value: { display: 12 } },
      ),
    ).toBe(true);
    expect(
      fieldValuesEqual(
        { kind: "scaled_int", value: { display: 12, raw: 100 } },
        { kind: "scaled_int", value: { display: 13 } },
      ),
    ).toBe(false);
    expect(
      fieldValuesEqual(
        { kind: "list", value: [{ kind: "u8", value: 1 }] },
        { kind: "list", value: [{ kind: "u8", value: 1 }] },
      ),
    ).toBe(true);

    // validateFieldValue for ScaledInt, Bitset, List, and unavailable fields
    const scaledField = {
      name: "strength",
      label: "Strength",
      field_type: {
        kind: "scaled_int" as const,
        storage: "u16" as const,
        raw_max: 255,
        display_max: 31,
      },
      constraints: { min: null, max: null, readonly: false },
    };
    expect(validateFieldValue(scaledField, { kind: "scaled_int", value: {} })).not.toBeNull();
    expect(
      validateFieldValue(scaledField, { kind: "scaled_int", value: { display: 32 } }),
    ).not.toBeNull();
    expect(
      validateFieldValue(scaledField, { kind: "scaled_int", value: { display: 31 } }),
    ).toBeNull();
    expect(
      validateFieldValue(scaledField, { kind: "scaled_int", value: { display: 12, raw: 100 } }),
    ).toBeNull();
    expect(
      validateFieldValue(scaledField, { kind: "scaled_int", value: { display: 31, raw: 100 } }),
    ).not.toBeNull();

    const bitsetField = {
      name: "certs",
      label: "Certifications",
      field_type: {
        kind: "bitset" as const,
        bits: [
          { bit: 0, label: "Helm" },
          { bit: 1, label: "Engine" },
          { bit: 2, label: "Radio" },
        ],
        min_selected: 1,
        max_selected: 2,
      },
      constraints: { min: null, max: null, readonly: false },
    };
    expect(validateFieldValue(bitsetField, { kind: "bitset", value: 0 })).not.toBeNull();
    expect(validateFieldValue(bitsetField, { kind: "bitset", value: 0b011 })).toBeNull();
    expect(validateFieldValue(bitsetField, { kind: "bitset", value: 0b111 })).not.toBeNull();
    // Preserved pre-existing undeclared bits are allowed; newly flipped undeclared bits are refused.
    expect(
      validateFieldValue(
        bitsetField,
        { kind: "bitset", value: 0b1000_0011 },
        { kind: "bitset", value: 0b1000_0001 },
      ),
    ).toBeNull();
    expect(
      validateFieldValue(
        bitsetField,
        { kind: "bitset", value: 0b1000_0001 },
        { kind: "bitset", value: 0b0000_0001 },
      ),
    ).not.toBeNull();
    expect(validateFieldValue(bitsetField, { kind: "bitset", value: 0b1000_0001 })).not.toBeNull();

    // Raw-only ScaledInt still checks display constraints.min / constraints.max.
    const boundedScaled = { ...scaledField, constraints: { min: 10, max: 20, readonly: false } };
    expect(
      validateFieldValue(boundedScaled, { kind: "scaled_int", value: { raw: 50 } }),
    ).not.toBeNull();
    expect(
      validateFieldValue(boundedScaled, { kind: "scaled_int", value: { raw: 124 } }),
    ).toBeNull();

    // List min_len counts non-empty items; gapless lists also refuse trailing empty_value below min.
    const listField = {
      name: "skills",
      label: "Skills",
      field_type: {
        kind: "list" as const,
        item_type: { kind: "u16" as const },
        item_constraints: { min: 1, max: 350, readonly: false },
        min_len: 1,
        max_len: 4,
        empty_value: { kind: "u16" as const, value: 0 },
        gapless: true,
      },
      constraints: { min: null, max: null, readonly: false },
    };
    const sparseListField = {
      ...listField,
      field_type: { ...listField.field_type, gapless: false },
    };
    expect(
      validateFieldValue(listField, { kind: "list", value: [{ kind: "u16", value: 0 }] }),
    ).not.toBeNull();
    expect(
      validateFieldValue(listField, {
        kind: "list",
        value: [
          { kind: "u16", value: 5 },
          { kind: "u16", value: 0 },
        ],
      }),
    ).toBe("Must be 1 to 350");
    expect(
      validateFieldValue(sparseListField, {
        kind: "list",
        value: [
          { kind: "u16", value: 5 },
          { kind: "u16", value: 0 },
        ],
      }),
    ).toBeNull();

    // Unavailable fields cannot be edited
    expect(
      validateFieldValue(scaledField, { kind: "scaled_int", value: { display: 10 } }, undefined, {
        state: "can_be_stored",
        reason: "No room in this layout yet.",
      }),
    ).toBe("No room in this layout yet.");
    expect(
      validateFieldValue(scaledField, { kind: "scaled_int", value: { display: 10 } }, undefined, {
        state: "not_stored",
        reason: "Always worked out from other values.",
      }),
    ).toBe("Always worked out from other values.");

    // parseRecordDetail parses availability and derived
    const detail = parseRecordDetail({
      record: SAMPLE_RECORD,
      names: {},
      limits: {},
      availability: {
        gear: {
          state: "can_be_stored",
          reason: "This layout does not store gear yet.",
          enable_action: {
            label: "Enable gear",
            impact: "Makes room for gear on every member.",
            field: "has_gear",
            value: { kind: "bool", value: true },
          },
        },
        trait: {
          state: "not_stored",
          reason: "Worked out from name and role.",
        },
      },
      derived: [
        {
          id: "trait_0",
          label: "Trait",
          value: "Steady",
          member: 0,
          group: "Basics",
          reason: "Derived from leader name and role.",
          decided_by: [
            { kind: "field", field: "name", label: "Name" },
            { kind: "record", record: { schema_id: "roles", id: "2" }, label: "Pilot" },
          ],
          items: [{ text: "Dash", detail: "Power 40", target: { schema_id: "skills", id: "1" } }],
        },
      ],
    });
    expect(detail.ok).toBe(true);
    if (detail.ok) {
      expect(detail.value.availability?.gear?.state).toBe("can_be_stored");
      expect(detail.value.derived?.[0]?.value).toBe("Steady");
    }
  });

  it("validates member order_field bounds, duplicates, out-of-range slots, and count conflicts", () => {
    const u8List = (...nums: number[]) => ({
      kind: "list" as const,
      value: nums.map((value) => ({ kind: "u8" as const, value })),
    });
    const crewSchema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        count_field: "crew_size",
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_size",
          label: "Crew size",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 4, readonly: false },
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
        },
      ],
    };
    const baseRecord: EntityRecord = {
      schema_id: "squads",
      id: "0",
      fields: {
        crew_size: { kind: "u8", value: 2 },
        crew_order: u8List(0, 1),
      },
    };
    const withOrder = (nums: number[]) =>
      updateDraftField(createDraft(baseRecord), "crew_order", u8List(...nums));

    // Valid reorder, shrink to min_count, and add with multiple 255 sentinels.
    expect(validateDraft(crewSchema, withOrder([1, 0]))).toEqual({});
    expect(validateDraft(crewSchema, withOrder([1]))).toEqual({});
    expect(validateDraft(crewSchema, withOrder([0, 1, 255, 255]))).toEqual({});

    // Below min_count and above max_count refused.
    expect(validateDraft(crewSchema, withOrder([])).crew_order).toBeTruthy();
    expect(validateDraft(crewSchema, withOrder([0, 1, 255, 255, 255])).crew_order).toBeTruthy();

    // Dynamic count_field limit (e.g. full free space) caps growth with plain reason.
    const fullSpaceLimits = {
      crew_size: { min: 1, max: 2, reason: "Free space is full" },
    };
    const cappedErr = validateDraft(crewSchema, withOrder([0, 1, 255]), fullSpaceLimits).crew_order;
    expect(cappedErr).toContain("Free space is full");

    // Below min_count uses min_count wording rather than free-space reason when min is not binding.
    const minTwoSchema: EntitySchema = {
      ...crewSchema,
      members: { ...crewSchema.members!, min_count: 2 },
    };
    const belowMinErr = validateDraft(minTwoSchema, withOrder([0]), {
      crew_size: { min: 2, max: 2, reason: "Free space is full" },
    }).crew_order;
    expect(belowMinErr).toBe("Needs at least 2 members");
    expect(belowMinErr).not.toContain("Free space is full");

    // When record countLimit.min is stricter than schema min_count, include its reason.
    const strictMinErr = validateDraft(crewSchema, withOrder([0]), {
      crew_size: { min: 2, max: 4, reason: "Scenario requires 2 members" },
    }).crew_order;
    expect(strictMinErr).toContain("Needs at least 2 members");
    expect(strictMinErr).toContain("Scenario requires 2 members");

    // Duplicate existing source slot index refused.
    expect(validateDraft(crewSchema, withOrder([0, 0])).crew_order).toMatch(/twice|duplicate/i);

    // Out-of-range non-sentinel index (>= baselineCount = 2) refused.
    expect(validateDraft(crewSchema, withOrder([0, 2])).crew_order).toBeTruthy();
    expect(validateDraft(crewSchema, withOrder([0, 99])).crew_order).toBeTruthy();

    // Conflicting order_field + count_field edits in one draft refused.
    const conflicting = updateDraftField(withOrder([0, 1, 255]), "crew_size", {
      kind: "u8",
      value: 3,
    });
    expect(validateDraft(crewSchema, conflicting).crew_order).toMatch(/count|same time/i);

    // Explicit can_add: false / can_remove: false guard.
    const lockedGrowSchema: EntitySchema = {
      ...crewSchema,
      members: {
        ...crewSchema.members!,
        can_add: false,
        can_remove: false,
        resize_reason: "Fixed crew size",
      },
    };
    expect(validateDraft(lockedGrowSchema, withOrder([0, 1, 255])).crew_order).toBe(
      "Fixed crew size",
    );
    expect(validateDraft(lockedGrowSchema, withOrder([0])).crew_order).toBe("Fixed crew size");

    // Same-length swap [0, 255] refused when can_add: false OR can_remove: false.
    const noAddOnly: EntitySchema = {
      ...crewSchema,
      members: { ...crewSchema.members!, can_add: false, can_remove: true, can_reorder: true },
    };
    const noRemoveOnly: EntitySchema = {
      ...crewSchema,
      members: { ...crewSchema.members!, can_add: true, can_remove: false, can_reorder: true },
    };
    const noReorderOnly: EntitySchema = {
      ...crewSchema,
      members: { ...crewSchema.members!, can_add: true, can_remove: true, can_reorder: false },
    };
    const omittedCaps: EntitySchema = {
      ...crewSchema,
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        count_field: "crew_size",
        order_field: "crew_order",
      },
    };
    expect(validateDraft(noAddOnly, withOrder([0, 255])).crew_order).toBeTruthy();
    expect(validateDraft(noRemoveOnly, withOrder([0, 255])).crew_order).toBeTruthy();
    expect(validateDraft(noReorderOnly, withOrder([1, 0])).crew_order).toMatch(/reorder/i);
    expect(validateDraft(noReorderOnly, withOrder([0, 1, 255]))).toEqual({});
    expect(validateDraft(omittedCaps, withOrder([0, 1, 255])).crew_order).toBeTruthy();
    expect(validateDraft(omittedCaps, withOrder([0])).crew_order).toBeTruthy();
    expect(validateDraft(omittedCaps, withOrder([1, 0])).crew_order).toBeTruthy();

    // Per-record member_capabilities overrides permissive schema defaults with its resize_reason.
    const lockedByRecord = {
      can_add: false,
      can_remove: false,
      can_reorder: false,
      resize_reason: "Shared crew cannot be copied when free space is full",
    };
    expect(
      validateDraft(crewSchema, withOrder([0, 1, 255]), {}, {}, lockedByRecord).crew_order,
    ).toBe("Shared crew cannot be copied when free space is full");
    expect(validateDraft(crewSchema, withOrder([0]), {}, {}, lockedByRecord).crew_order).toBe(
      "Shared crew cannot be copied when free space is full",
    );
    expect(validateDraft(crewSchema, withOrder([1, 0]), {}, {}, lockedByRecord).crew_order).toBe(
      "Shared crew cannot be copied when free space is full",
    );
  });

  it("allows editing a CanBeStored field in the same draft once its EnableStorageAction is staged", () => {
    const schema: EntitySchema = {
      id: "squads",
      label: "Squads",
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
        },
        {
          name: "crew_0_gear",
          label: "Gear",
          field_type: { kind: "u8" },
          constraints: { min: 0, max: 50, readonly: false },
        },
      ],
    };
    const availability = {
      crew_0_gear: {
        state: "can_be_stored" as const,
        reason: "Layout lacks gear.",
        enable_action: {
          label: "Enable gear",
          impact: "Adds a gear slot to every member.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
    };
    const base: EntityRecord = {
      schema_id: "squads",
      id: "0",
      fields: { has_gear: { kind: "bool", value: false } },
    };

    // Without staging has_gear, editing crew_0_gear is refused and excluded.
    const blocked = updateDraftField(createDraft(base), "crew_0_gear", { kind: "u8", value: 4 });
    expect(validateDraft(schema, blocked, {}, availability).crew_0_gear).toBe("Layout lacks gear.");
    expect(buildChangedFields(schema, blocked, availability)).toEqual({});

    // Once has_gear is staged to true, editing crew_0_gear is valid and included.
    const enabled = updateDraftField(blocked, "has_gear", { kind: "bool", value: true });
    expect(validateDraft(schema, enabled, {}, availability)).toEqual({});
    expect(buildChangedFields(schema, enabled, availability)).toEqual({
      has_gear: { kind: "bool", value: true },
      crew_0_gear: { kind: "u8", value: 4 },
    });

    // Reverting has_gear back to baseline clears dependent crew_0_gear from values and dirtyFields.
    const reverted = updateDraftField(
      enabled,
      "has_gear",
      { kind: "bool", value: false },
      availability,
    );
    expect(reverted.dirtyFields.size).toBe(0);
    expect(reverted.values.crew_0_gear).toBeUndefined();
    expect(validateDraft(schema, reverted, {}, availability)).toEqual({});
    expect(
      dependentFieldsToClear(availability, "has_gear", { kind: "bool", value: false }, base.fields),
    ).toEqual(["crew_0_gear"]);
  });

  it("clears moved or removed member edits on order_field change while keeping unmoved slots", () => {
    const u8List = (...nums: number[]) => ({
      kind: "list" as const,
      value: nums.map((value) => ({ kind: "u8" as const, value })),
    });
    const field = (slot: number) => ({
      name: `crew_${slot}_lvl`,
      label: `Member ${slot + 1} level`,
      field_type: { kind: "u8" as const },
      constraints: { min: 1, max: 100, readonly: false },
      display: {
        short_label: "Level",
        group: "Crew",
        member: slot,
        names: null,
        picture: null,
        technical: false,
      },
    });
    const schema: EntitySchema = {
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
        },
        field(0),
        field(1),
        field(2),
      ],
    };
    const base: EntityRecord = {
      schema_id: "squads",
      id: "0",
      fields: {
        crew_order: u8List(0, 1, 2),
        crew_0_lvl: { kind: "u8", value: 10 },
        crew_1_lvl: { kind: "u8", value: 20 },
        crew_2_lvl: { kind: "u8", value: 30 },
      },
    };

    // (a) Edit slot 0 then reorder [1, 0, 2] -> slot 0 & 1 cleared, slot 2 kept.
    let d = updateDraftField(
      createDraft(base),
      "crew_0_lvl",
      { kind: "u8", value: 99 },
      {},
      schema,
    );
    d = updateDraftField(d, "crew_2_lvl", { kind: "u8", value: 44 }, {}, schema);
    d = updateDraftField(d, "crew_order", u8List(1, 0, 2), {}, schema);
    expect(buildChangedFields(schema, d)).toEqual({
      crew_order: u8List(1, 0, 2),
      crew_2_lvl: { kind: "u8", value: 44 },
    });

    // (b) Edit slot 0 & middle slot 1 then remove middle slot [0, 1, 2] -> [0, 2] -> slot 0 kept, slot 1 & 2 cleared.
    let b = updateDraftField(
      createDraft(base),
      "crew_0_lvl",
      { kind: "u8", value: 15 },
      {},
      schema,
    );
    b = updateDraftField(b, "crew_1_lvl", { kind: "u8", value: 88 }, {}, schema);
    b = updateDraftField(b, "crew_order", u8List(0, 2), {}, schema);
    expect(buildChangedFields(schema, b)).toEqual({
      crew_0_lvl: { kind: "u8", value: 15 },
      crew_order: u8List(0, 2),
    });

    // (c) Add slot -> edit new slot 2 -> move new slot [0, 1, 255] -> [0, 255, 1] -> new slot edit cleared.
    const twoBase: EntityRecord = {
      schema_id: "squads",
      id: "0",
      fields: {
        crew_order: u8List(0, 1),
        crew_0_lvl: { kind: "u8", value: 10 },
        crew_1_lvl: { kind: "u8", value: 20 },
      },
    };
    let c = updateDraftField(createDraft(twoBase), "crew_order", u8List(0, 1, 255), {}, schema);
    c = updateDraftField(c, "crew_2_lvl", { kind: "u8", value: 77 }, {}, schema);
    c = updateDraftField(c, "crew_order", u8List(0, 255, 1), {}, schema);
    expect(c.values.crew_2_lvl).toBeUndefined();
    expect(buildChangedFields(schema, c)).toEqual({
      crew_order: u8List(0, 255, 1),
    });

    // (d) Edit slot 1 -> remove [0] -> re-add [0, 255] -> stale slot 1 edit never resurrects.
    let r = updateDraftField(
      createDraft(twoBase),
      "crew_1_lvl",
      { kind: "u8", value: 66 },
      {},
      schema,
    );
    r = updateDraftField(r, "crew_order", u8List(0), {}, schema);
    r = updateDraftField(r, "crew_order", u8List(0, 255), {}, schema);
    expect(buildChangedFields(schema, r)).toEqual({
      crew_order: u8List(0, 255),
    });

    // Direct helper check on cleanMemberEditsOnOrderChange.
    expect(
      cleanMemberEditsOnOrderChange(schema, "crew_order", u8List(0, 1, 2), u8List(0, 2)),
    ).toEqual(["crew_1_lvl", "crew_2_lvl"]);
    // Non-order numeric lists (e.g. moves/items) must never clear member edits.
    expect(
      cleanMemberEditsOnOrderChange(schema, "crew_0_skills", u8List(1, 2), u8List(3, 4)),
    ).toEqual([]);

    // Explicit edit to a replacement sentinel slot matching the removed member's baseline stays dirty.
    let rep = createDraft({
      schema_id: "squads",
      id: "0",
      fields: {
        crew_order: u8List(0, 1),
        crew_0_lvl: { kind: "u8", value: 12 },
        crew_1_lvl: { kind: "u8", value: 18 },
      },
    });
    rep = updateDraftField(rep, "crew_order", u8List(0, 255), {}, schema);
    rep = updateDraftField(rep, "crew_1_lvl", { kind: "u8", value: 18 }, {}, schema);
    expect(buildChangedFields(schema, rep)).toEqual({
      crew_order: u8List(0, 255),
      crew_1_lvl: { kind: "u8", value: 18 },
    });
  });

  it("parses optional member_capabilities in parseRecordDetail", () => {
    const parsed = parseRecordDetail({
      record: { schema_id: "squads", id: "0", fields: {} },
      names: {},
      limits: {},
      member_capabilities: {
        can_add: false,
        can_remove: false,
        can_reorder: false,
        resize_reason: "Not enough free space left in this game file to copy this shared group.",
      },
    });
    expect(parsed.ok).toBe(true);
    if (parsed.ok) {
      expect(parsed.value.member_capabilities).toEqual({
        can_add: false,
        can_remove: false,
        can_reorder: false,
        resize_reason: "Not enough free space left in this game file to copy this shared group.",
      });
    }
  });

  it("includes edits to a can_be_stored field when its enable_action is staged in draft", () => {
    const schema: EntitySchema = {
      id: "squads",
      label: "Squads",
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
        },
        {
          name: "gear",
          label: "Gear",
          field_type: { kind: "u16" },
          constraints: { readonly: false, min: 0, max: 300 },
        },
      ],
    };
    const availability = {
      gear: {
        state: "can_be_stored" as const,
        reason: "Not stored yet.",
        enable_action: {
          label: "Enable gear",
          impact: "Makes room for gear.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
    };
    let draft = createDraft({
      schema_id: "squads",
      id: "0",
      fields: { has_gear: { kind: "bool", value: false } },
    });
    draft = updateDraftField(draft, "gear", { kind: "u16", value: 12 });
    expect(buildChangedFields(schema, draft, availability)).toEqual({});
    draft = updateDraftField(draft, "has_gear", { kind: "bool", value: true });
    expect(buildChangedFields(schema, draft, availability)).toEqual({
      has_gear: { kind: "bool", value: true },
      gear: { kind: "u16", value: 12 },
    });
  });

  it("preserves baseline reserved bits when validating bitset list items", () => {
    const field: EntitySchema["fields"][number] = {
      name: "flag_list",
      label: "Flags",
      field_type: {
        kind: "list",
        item_type: {
          kind: "bitset",
          bits: [{ bit: 0, label: "Active" }],
        },
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 4,
      },
      constraints: { min: null, max: null, readonly: false },
    };
    const base = { kind: "list" as const, value: [{ kind: "bitset" as const, value: 128 }] };
    // Toggling declared bit 0 while keeping reserved bit 7 (128 -> 129) is valid.
    expect(
      validateFieldValue(field, { kind: "list", value: [{ kind: "bitset", value: 129 }] }, base),
    ).toBeNull();
    // Inventing an undeclared bit not present in baseline (128 -> 64) is refused.
    expect(
      validateFieldValue(field, { kind: "list", value: [{ kind: "bitset", value: 64 }] }, base),
    ).toContain("undeclared");
    // Removing an item and adding a fresh 0 item ([128, 256] -> [256, 0]) is valid.
    const twoReserved = {
      kind: "list" as const,
      value: [
        { kind: "bitset" as const, value: 128 },
        { kind: "bitset" as const, value: 256 },
      ],
    };
    expect(
      validateFieldValue(
        field,
        {
          kind: "list",
          value: [
            { kind: "bitset", value: 256 },
            { kind: "bitset", value: 0 },
          ],
        },
        twoReserved,
      ),
    ).toBeNull();
    // Reordering bitset items with distinct reserved bits ([128, 0] -> [0, 128]) is valid.
    const multiBase = {
      kind: "list" as const,
      value: [
        { kind: "bitset" as const, value: 128 },
        { kind: "bitset" as const, value: 0 },
      ],
    };
    expect(
      validateFieldValue(
        field,
        {
          kind: "list",
          value: [
            { kind: "bitset", value: 0 },
            { kind: "bitset", value: 128 },
          ],
        },
        multiBase,
      ),
    ).toBeNull();
  });

  it("allows reordering read-only list items against baseline while still rejecting edited values", () => {
    const field: EntitySchema["fields"][number] = {
      name: "tags",
      label: "Tags",
      field_type: {
        kind: "list",
        item_type: { kind: "text", max_len: 12 },
        item_constraints: { min: null, max: null, readonly: true },
        min_len: 1,
        max_len: 3,
      },
      constraints: { min: null, max: null, readonly: false },
    };
    const base = {
      kind: "list" as const,
      value: [
        { kind: "text" as const, value: "Alpha" },
        { kind: "text" as const, value: "Beta" },
      ],
    };
    // Reordering unchanged read-only items is allowed.
    expect(
      validateFieldValue(
        field,
        {
          kind: "list",
          value: [
            { kind: "text", value: "Beta" },
            { kind: "text", value: "Alpha" },
          ],
        },
        base,
      ),
    ).toBeNull();
    // Introducing an edited item value is still refused.
    expect(
      validateFieldValue(
        field,
        {
          kind: "list",
          value: [
            { kind: "text", value: "Gamma" },
            { kind: "text", value: "Beta" },
          ],
        },
        base,
      ),
    ).toContain("can't be changed");
  });

  it("exempts unchanged loaded out-of-range list items when editing another item", () => {
    const field: EntitySchema["fields"][number] = {
      name: "moves",
      label: "Moves",
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 350, readonly: false },
        min_len: 1,
        max_len: 4,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
      },
      constraints: { min: null, max: null, readonly: false },
    };
    const base = {
      kind: "list" as const,
      value: [
        { kind: "u16" as const, value: 999 },
        { kind: "u16" as const, value: 1 },
      ],
    };
    expect(
      validateFieldValue(
        field,
        {
          kind: "list",
          value: [
            { kind: "u16", value: 999 },
            { kind: "u16", value: 2 },
          ],
        },
        base,
      ),
    ).toBeNull();
    // Newly introduced out-of-range item is still refused.
    expect(
      validateFieldValue(
        field,
        {
          kind: "list",
          value: [
            { kind: "u16", value: 999 },
            { kind: "u16", value: 500 },
          ],
        },
        base,
      ),
    ).toContain("1 to 350");
  });
});
