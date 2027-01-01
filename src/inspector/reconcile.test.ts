import { describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type {
  AuthoringDiagnostic,
  EntityResource,
  EntitySchema,
  FieldDescriptor,
  FieldType,
  FieldValue,
} from "../ipc/types";
import {
  createAttempts,
  createWords,
  deleteWords,
  diagnosticText,
  placeDiagnostics,
  recordAction,
  suggestRecord,
  updateWords,
} from "./reconcile";

const LAMPS: EntitySchema = {
  id: "lamps",
  label: "Lamps",
  fields: [
    {
      name: "name",
      label: "Name",
      field_type: { kind: "text", max_len: 300 },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "glow",
      label: "Glow",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 63, readonly: false },
    },
    {
      name: "room",
      label: "Room",
      field_type: { kind: "entity_ref", target_schema: "rooms" },
      constraints: { min: null, max: null, readonly: false },
    },
  ],
  operations: ["read", "update", "create", "delete"],
};
const GLOW = LAMPS.fields[1] as FieldDescriptor;
const PLAIN = {
  short_label: null,
  group: null,
  member: null,
  names: null,
  picture: null,
  technical: false,
};
const LIST = {
  kind: "list",
  item_constraints: GLOW.constraints,
  min_len: 0,
  max_len: 3,
} as const;
const problem = (over: Partial<AuthoringDiagnostic> = {}): AuthoringDiagnostic => ({
  code: "FIELD_OUT_OF_RANGE",
  severity: "error",
  resource_ref: "x",
  field_path: "/fields/glow",
  message: "Glow 99 is too high",
  constraints: {},
  suggested_fix: "Use 0 to 63.",
  ...over,
});
const RESOURCE: EntityResource = {
  kind: "entity",
  ref: "New record in Lamps",
  op: "create",
  schema_id: "lamps",
  fields: { glow: { kind: "u8", value: 1 } },
};
const answer = (mode: string, over = {}) => ({
  project_id: "p1",
  rev: 4,
  mode,
  ok: true,
  resolved_order: [],
  resolved_refs: {},
  planned_operations: [],
  patch_count: 1,
  bytes_changed: 1,
  diagnostics: [],
  ...over,
});
const proposal = (over = {}) => ({
  id: "prop-1",
  project_id: "p1",
  request_id: "edit-1-1",
  expected_revision: 4,
  patch_json: "{}",
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 0,
  ...over,
});

function run(replies: readonly (() => unknown)[], isWanted = () => true) {
  let at = 0;
  const invokeCommand = vi.fn(async (_name: string, _params: unknown) => replies[at++]?.());
  const client = { invokeCommand } as unknown as StudioClient;
  const target = { client, projectId: "p1", rev: 4 };
  return { invokeCommand, result: suggestRecord(target, RESOURCE, "edit-1-1", isWanted) };
}
const fail = (error: unknown) => () => {
  throw error;
};

describe("recordAction", () => {
  const cap = (available: boolean, reason: string | null) => [
    { kind: "entity_create", available, reason } as const,
  ];
  it("offers only what the kind of record lists, and says why it can't be used", () => {
    const { operations: _, ...older } = LAMPS;
    expect(recordAction(older, cap(true, null), "create")).toBeNull();
    expect(recordAction({ ...LAMPS, operations: ["read"] }, cap(true, null), "create")).toBeNull();
    expect(recordAction(LAMPS, cap(true, null), "create")).toEqual({ reason: null });
    expect(recordAction(LAMPS, cap(false, "no free room"), "create")).toEqual({
      reason: "no free room",
    });
    expect(recordAction(LAMPS, [], "delete")?.reason).toMatch(/can't delete/);
  });
});

describe("suggestRecord", () => {
  it("checks first, then suggests, with only the keys the runtime takes", async () => {
    const { result, invokeCommand } = run([
      () => answer("dry_run"),
      () =>
        answer("propose", {
          proposal: proposal(),
          diagnostics: [problem({ severity: "warning" })],
        }),
    ]);
    expect(await result).toMatchObject({
      kind: "suggested",
      proposal: { id: "prop-1" },
      warnings: [{ severity: "warning" }],
    });
    const sent = { project_id: "p1", expected_revision: 4, resources: [RESOURCE] };
    expect(invokeCommand.mock.calls).toEqual([
      ["authoring_reconcile", { ...sent, mode: "dry_run" }],
      ["authoring_reconcile", { ...sent, mode: "propose", request_id: "edit-1-1" }],
    ]);
  });

  it("suggests nothing after a check that failed, or once it isn't wanted", async () => {
    const refused = run([() => answer("dry_run", { ok: false, diagnostics: [problem()] })]);
    expect(await refused.result).toMatchObject({ kind: "refused", diagnostics: [problem()] });
    expect(refused.invokeCommand).toHaveBeenCalledTimes(1);
    const left = run([() => answer("dry_run")], () => false);
    await left.result;
    expect(left.invokeCommand).toHaveBeenCalledTimes(1);
  });

  it("never fails without saying so", async () => {
    const { result } = run([() => answer("dry_run", { ok: false })]);
    expect(await result).toMatchObject({
      kind: "failed",
      message: expect.stringMatching(/no reason/),
    });
  });

  it("reads problems from an error too", async () => {
    const error = { code: "INVALID_PARAMS", message: "It failed", diagnostics: [problem()] };
    const { result } = run([() => answer("dry_run"), fail(error)]);
    expect(await result).toEqual({ kind: "refused", diagnostics: [problem()] });
  });

  it.each([
    ["a newer version", fail({ code: "REVISION_CONFLICT", message: "head is 5" }), "conflict"],
    ["no suggestion", () => answer("propose"), "unknown"],
    ["a lost reply", fail(new Error("Cut off")), "unknown"],
    ["a refusal", fail({ code: "INVALID_PARAMS", message: "No room" }), "failed"],
    [
      "one that is decided already",
      () => answer("propose", { proposal: proposal({ status: "rejected" }) }),
      "failed",
    ],
  ])("tells %s from a suggestion", async (_, reply, kind) => {
    expect((await run([() => answer("dry_run"), reply]).result).kind).toBe(kind);
  });
});

describe("an answer about something else", () => {
  it.each([
    ["version", { rev: 5 }],
    ["project", { project_id: "p2" }],
    ["mode", { mode: "dry_run" }],
  ])("isn't taken for a suggestion when the %s differs", async (_, over) => {
    const { result } = run([
      () => answer("dry_run"),
      () => answer("propose", { proposal: proposal(), ...over }),
    ]);
    expect((await result).kind).toBe("unknown");
  });

  it.each([
    ["version", { rev: 5 }],
    ["project", { project_id: "p2" }],
    ["mode", { mode: "propose" }],
  ])("isn't taken for a check when the %s differs", async (_, over) => {
    const { result, invokeCommand } = run([
      () => answer("dry_run", over),
      () => answer("propose", { proposal: proposal() }),
    ]);
    expect((await result).kind).toBe("failed");
    expect(invokeCommand).toHaveBeenCalledTimes(1);
  });
});

describe("createAttempts", () => {
  const target = { client: {} as StudioClient, projectId: "p1", rev: 4 };
  const glow = (value: number, ref = "x"): EntityResource => ({
    ...RESOURCE,
    ref,
    fields: { glow: { kind: "u8", value }, name: { kind: "text", value: "Pier" } },
  });

  it("repeats a try as it was first sent, whatever it is called by now", () => {
    const attempts = createAttempts();
    const first = attempts.start(target, glow(1, "New record: r-1"));
    expect(first.resource.ref).toBe("New record: r-1");
    expect(attempts.start(target, glow(1, "New record: Cellar"))).toEqual(first);
    const { glow: g, name } = glow(1).fields ?? {};
    const reordered = { ...glow(1), fields: { name, glow: g } } as EntityResource;
    expect(attempts.start(target, reordered)).toEqual(first);
    // Trying something else in between doesn't forget it.
    const other = attempts.start(target, glow(2));
    expect(other.id).not.toBe(first.id);
    expect(attempts.start(target, glow(1))).toEqual(first);
  });

  it("starts anew for another version, or once it is over", () => {
    const attempts = createAttempts();
    const first = attempts.start(target, glow(1));
    expect(attempts.start({ ...target, rev: 5 }, glow(1)).id).not.toBe(first.id);
    attempts.end(first);
    expect(attempts.start(target, glow(1)).id).not.toBe(first.id);
  });
});

describe("placeDiagnostics", () => {
  const text = "Glow 99 is too high. Use 0 to 63.";
  it.each(["/fields/glow", "/resources/0/fields/glow", "/fields/glow/value/2"])(
    "puts %s on its field",
    (field_path) => {
      expect(placeDiagnostics([problem({ field_path })], new Set(["glow"]))).toEqual({
        fields: { glow: text },
        rest: [],
      });
    },
  );
  it("keeps every other one, and all for one field", () => {
    const others = [null, "/schema_id", "/fields/hidden", "/resources/3/fields/glow"];
    const all = [...others, "/fields/glow", "/fields/glow"];
    const placed = placeDiagnostics(
      all.map((field_path) => problem({ field_path })),
      new Set(["glow"]),
    );
    expect(placed.rest).toEqual(others.map(() => text));
    expect(placed.fields).toEqual({ glow: `${text} ${text}` });
  });
});

describe("what a suggestion is called", () => {
  const links = {
    nameOf: (_: string, id: string) => (id === "r-1" ? "Cellar" : undefined),
  } as never;
  const room = { kind: "entity_ref", value: "r-1" } as const;
  it("says it in the names on screen", () => {
    const values = { name: { kind: "text", value: " Pier " }, room } as const;
    expect(createWords(LAMPS, values, links)).toBe("New record in Lamps: Pier, Room Cellar");
    expect(createWords(LAMPS, {}, links)).toBe("New record in Lamps");
    const changes = { room, glow: { kind: "u8", value: 7 } } as const;
    expect(updateWords(LAMPS, "Pier", changes, links)).toBe(
      "Change Pier: Glow to 7, Room to Cellar",
    );
    expect(deleteWords(LAMPS, "Pier")).toBe("Delete Pier from Lamps");
  });
  it("never says where an unnamed record is", () => {
    const changes = { room: { kind: "entity_ref", value: "0x0012c0" } } as const;
    expect(updateWords(LAMPS, "Pier", changes, links)).toBe("Change Pier: Room changed");
    expect(updateWords(LAMPS, "Pier", changes, null)).toBe("Change Pier: Room changed");
    expect(createWords(LAMPS, changes, links)).toBe("New record in Lamps");
  });
  it("stays on one line, and not too long", () => {
    const words = createWords(LAMPS, { name: { kind: "text", value: "a\nb".repeat(200) } }, links);
    expect(words).not.toContain("\n");
    expect(words.length).toBeLessThanOrEqual(200);
  });

  it.each<[string, FieldType, FieldValue, string]>([
    ["a pointer", { kind: "pointer" }, { kind: "pointer", value: 0x8123456 }, "changed"],
    ["bytes", { kind: "bytes", len: 2 }, { kind: "bytes", value: [1, 171] }, "changed"],
    [
      "a list of flags",
      { ...LIST, item_type: { kind: "bitset", bits: [] } },
      { kind: "list", value: [{ kind: "bitset", value: 171 }] },
      "changed",
    ],
    [
      "an amount only the game can read",
      { kind: "scaled_int", unit: null } as unknown as FieldType,
      { kind: "scaled_int", value: { raw: 171 } } as FieldValue,
      "changed",
    ],
    ["a named number", { kind: "u8" }, { kind: "u8", value: 45 }, "to Rope"],
    [
      "a list of them",
      { ...LIST, item_type: { kind: "u8" } },
      { kind: "list", value: [{ kind: "u8", value: 45 }] },
      "to Rope",
    ],
  ])("never says %s as it is stored", (_, field_type, value, said) => {
    const schema = {
      ...LAMPS,
      fields: [{ ...GLOW, name: "x", label: "Prize", field_type }],
    };
    const isNamed = said === "to Rope";
    const rope = () => (isNamed ? [{ value: 45, name: "Rope" }] : undefined);
    expect(updateWords(schema, "Pier", { x: value }, null, rope)).toBe(
      `Change Pier: Prize ${said}`,
    );
  });

  it("doesn't say the number while its name isn't known", () => {
    const display = { ...PLAIN, names: "items" };
    const schema = { ...LAMPS, fields: [{ ...GLOW, display }] };
    expect(
      updateWords(schema, "Pier", { glow: { kind: "u8", value: 45 } }, null, () => undefined),
    ).toBe("Change Pier: Glow changed");
  });

  it("passes the runtime's rules for such words, whatever a record is called", () => {
    const name = `\u202e${"\u{1f600}".repeat(300)}\u0007`;
    const words = deleteWords(LAMPS, name);
    expect(words).toMatch(/^Delete \u{1f600}+…$/u);
    expect([...words]).toHaveLength(200);
  });
});

describe("a problem that names a place in the file", () => {
  it.each([
    ["pointer site 0x81A3F0 holds 0x08123456", "Try 0x100.", "The game's data doesn't allow it."],
    ["Glow 99 is too high", "Use 0x3F or less", "Glow 99 is too high."],
  ])("is said without it: %s", (message, suggested_fix, said) => {
    expect(diagnosticText(problem({ message, suggested_fix }))).toBe(said);
  });

  it("nor when the whole request failed", async () => {
    const { result } = run([fail({ code: "INVALID_PARAMS", message: "bad header at 0x1F0" })]);
    expect(await result).toMatchObject({ message: "The game's data doesn't allow it." });
  });
});
