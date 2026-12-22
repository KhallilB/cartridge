import type {
  CapabilityDescriptor,
  EntitySchema,
  FieldDescriptor,
  ParseResult,
} from "../ipc/types";

export type FieldValue =
  | { readonly kind: "u8" | "u16" | "u32" | "pointer"; readonly value: number }
  | { readonly kind: "bool"; readonly value: boolean }
  | { readonly kind: "text" | "enum"; readonly value: string }
  | { readonly kind: "bytes"; readonly value: readonly number[] };

export type EntityRecord = {
  readonly schema_id: string;
  readonly id: string;
  readonly fields: Readonly<Record<string, FieldValue>>;
};
export type InspectorDraft = {
  readonly baseline: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly dirtyFields: ReadonlySet<string>;
};
export type EditCapability = { readonly editable: boolean; readonly reason: string | null };

const INT_MAX = { u8: 255, u16: 65535, u32: 4294967295, pointer: 4294967295 } as const;
const PTR_RE = /^(?:0x)?([0-9a-fA-F]{1,8})$/;
const HEX_RE = /^[0-9a-fA-F]*$/;
const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const inRange = (v: unknown, max: number): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0 && v <= max;

export const formatPointer = (n: number) =>
  `0x${(n >>> 0).toString(16).toUpperCase().padStart(8, "0")}`;
export const formatBytes = (b: readonly number[]) =>
  b.map((x) => (x & 0xff).toString(16).toUpperCase().padStart(2, "0")).join(" ");

export const parsePointerText = (raw: string): ParseResult<FieldValue> => {
  const m = PTR_RE.exec(raw.trim());
  return m?.[1]
    ? { ok: true, value: { kind: "pointer", value: Number.parseInt(m[1], 16) } }
    : { ok: false, error: "Not a hex number" };
};

export const parseBytesText = (raw: string, len: number): ParseResult<FieldValue> => {
  const h = raw.replace(/[\s,]+/g, "");
  if (!HEX_RE.test(h)) return { ok: false, error: "Hex digits only" };
  if (h.length !== len * 2) return { ok: false, error: `Needs ${len} bytes` };
  const value = Array.from({ length: len }, (_, i) =>
    Number.parseInt(h.slice(i * 2, i * 2 + 2), 16),
  );
  return { ok: true, value: { kind: "bytes", value } };
};

export const resolveIntBounds = (f: FieldDescriptor) => {
  const k = f.field_type.kind;
  if (k !== "u8" && k !== "u16" && k !== "u32") return null;
  return {
    min: f.constraints.min !== null ? Math.max(0, f.constraints.min) : 0,
    max: f.constraints.max !== null ? Math.min(INT_MAX[k], f.constraints.max) : INT_MAX[k],
  };
};

export const defaultFieldValue = (f: FieldDescriptor): FieldValue => {
  const ft = f.field_type;
  if (ft.kind === "u8" || ft.kind === "u16" || ft.kind === "u32")
    return { kind: ft.kind, value: f.constraints.min ?? 0 };
  if (ft.kind === "bool") return { kind: "bool", value: false };
  if (ft.kind === "text") return { kind: "text", value: "" };
  if (ft.kind === "pointer") return { kind: "pointer", value: 0 };
  if (ft.kind === "enum") return { kind: "enum", value: ft.variants[0] ?? "" };
  return { kind: "bytes", value: new Array<number>(ft.len).fill(0) };
};

export const fieldValuesEqual = (a?: FieldValue, b?: FieldValue): boolean =>
  !!a &&
  !!b &&
  a.kind === b.kind &&
  (a.kind === "bytes" && b.kind === "bytes"
    ? a.value.length === b.value.length && a.value.every((v, i) => v === b.value[i])
    : a.value === b.value);

export const createDraft = (r: EntityRecord): InspectorDraft => ({
  baseline: r.fields,
  values: { ...r.fields },
  dirtyFields: new Set(),
});

export const updateDraftField = (
  d: InspectorDraft,
  name: string,
  val: FieldValue,
): InspectorDraft => {
  const dirtyFields = new Set(d.dirtyFields);
  fieldValuesEqual(d.baseline[name], val) ? dirtyFields.delete(name) : dirtyFields.add(name);
  return { baseline: d.baseline, values: { ...d.values, [name]: val }, dirtyFields };
};

export const discardDraft = (d: InspectorDraft): InspectorDraft => ({
  baseline: d.baseline,
  values: { ...d.baseline },
  dirtyFields: new Set(),
});

/** A record's own name when its schema has a text field for one. */
export function recordLabel(schema: EntitySchema | undefined, record: EntityRecord): string {
  const named = schema?.fields.find((f) => f.field_type.kind === "text");
  const value = named && record.fields[named.name];
  const name = value?.kind === "text" ? value.value.trim() : "";
  return name || `${schema?.label ?? record.schema_id} ${record.id}`;
}

export function validateFieldValue(
  f: FieldDescriptor,
  v?: FieldValue,
  base?: FieldValue,
): string | null {
  const ft = f.field_type;
  if (!v || v.kind !== ft.kind) return `Expected ${ft.kind}`;
  if (f.constraints.readonly && base)
    return fieldValuesEqual(base, v) ? null : "This field is read only";
  if (ft.kind === "u8" || ft.kind === "u16" || ft.kind === "u32") {
    const b = resolveIntBounds(f);
    if (typeof v.value !== "number" || !Number.isSafeInteger(v.value))
      return "Must be a whole number";
    if (b && (v.value < b.min || v.value > b.max)) return `Must be between ${b.min} and ${b.max}`;
  } else if (ft.kind === "text" && v.kind === "text" && v.value.length > ft.max_len) {
    return `Must be at most ${ft.max_len} characters`;
  } else if (ft.kind === "enum" && v.kind === "enum" && !ft.variants.includes(v.value)) {
    return "Pick an option from the list";
  } else if (ft.kind === "pointer" && v.kind === "pointer" && !inRange(v.value, INT_MAX.pointer)) {
    return "Must be a 32-bit address";
  } else if (ft.kind === "bytes" && v.kind === "bytes") {
    if (v.value.length !== ft.len) return `Must contain ${ft.len} bytes`;
    if (v.value.some((x) => !inRange(x, 255))) return "Each byte must be 0 to 255";
  }
  return null;
}

export function validateDraft(
  s: EntitySchema,
  d: InspectorDraft,
): Readonly<Record<string, string>> {
  const out: Record<string, string> = {};
  for (const f of s.fields) {
    const err = validateFieldValue(f, d.values[f.name], d.baseline[f.name]);
    if (err) out[f.name] = err;
  }
  return out;
}

export function buildChangedFields(
  s: EntitySchema,
  d: InspectorDraft,
): Readonly<Record<string, FieldValue>> {
  const fields: Record<string, FieldValue> = {};
  for (const f of s.fields) {
    const v = d.values[f.name];
    if (
      !f.constraints.readonly &&
      d.dirtyFields.has(f.name) &&
      v &&
      !fieldValuesEqual(d.baseline[f.name], v)
    ) {
      fields[f.name] = v;
    }
  }
  return fields;
}

export const buildEntityProposePayload = (
  projectId: string,
  requestId: string,
  expectedRevision: number,
  schemaId: string,
  entityId: string,
  fields: Readonly<Record<string, FieldValue>>,
): Record<string, unknown> => ({
  project_id: projectId,
  request_id: requestId,
  expected_revision: expectedRevision,
  schema_id: schemaId,
  entity_id: entityId,
  fields,
});

export const resolveEditCapability = (caps: readonly CapabilityDescriptor[]): EditCapability => {
  const cap = caps.find((c) => c.kind === "entity_edit");
  return cap?.available
    ? { editable: true, reason: null }
    : { editable: false, reason: cap?.reason ?? "Records can't be edited here." };
};

export function parseWireField(raw: unknown): ParseResult<FieldValue> {
  if (!isObj(raw) || typeof raw.kind !== "string")
    return { ok: false, error: "invalid FieldValue" };
  if (raw.kind === "u8" || raw.kind === "u16" || raw.kind === "u32" || raw.kind === "pointer") {
    return inRange(raw.value, INT_MAX[raw.kind])
      ? { ok: true, value: { kind: raw.kind, value: raw.value } }
      : { ok: false, error: `invalid ${raw.kind}` };
  }
  if (raw.kind === "bool" && typeof raw.value === "boolean")
    return { ok: true, value: { kind: "bool", value: raw.value } };
  if ((raw.kind === "text" || raw.kind === "enum") && typeof raw.value === "string") {
    return { ok: true, value: { kind: raw.kind, value: raw.value } };
  }
  if (raw.kind === "bytes" && Array.isArray(raw.value) && raw.value.every((n) => inRange(n, 255))) {
    return { ok: true, value: { kind: "bytes", value: raw.value } };
  }
  return { ok: false, error: `invalid ${raw.kind}` };
}

function parseEntityRecord(raw: unknown): ParseResult<EntityRecord> {
  if (
    !isObj(raw) ||
    typeof raw.schema_id !== "string" ||
    typeof raw.id !== "string" ||
    !isObj(raw.fields)
  ) {
    return { ok: false, error: "invalid entity record" };
  }
  const fields: Record<string, FieldValue> = {};
  for (const [k, v] of Object.entries(raw.fields)) {
    const p = parseWireField(v);
    if (!p.ok) return p;
    fields[k] = p.value;
  }
  return { ok: true, value: { schema_id: raw.schema_id, id: raw.id, fields } };
}

export function parseEntityGetResponse(raw: unknown): ParseResult<{
  readonly project_id: string;
  readonly rev: number;
  readonly record: EntityRecord;
}> {
  if (
    !isObj(raw) ||
    typeof raw.project_id !== "string" ||
    !raw.project_id.trim() ||
    !inRange(raw.rev, Number.MAX_SAFE_INTEGER)
  ) {
    return { ok: false, error: "invalid EntityGetResponse" };
  }
  const record = parseEntityRecord(raw.record);
  if (!record.ok) return record;
  return {
    ok: true,
    value: { project_id: raw.project_id, rev: raw.rev, record: record.value },
  };
}

export function parseEntityGetBatchResponse(raw: unknown): ParseResult<{
  readonly project_id: string;
  readonly rev: number;
  readonly records: readonly EntityRecord[];
}> {
  if (
    !isObj(raw) ||
    typeof raw.project_id !== "string" ||
    !raw.project_id.trim() ||
    !inRange(raw.rev, Number.MAX_SAFE_INTEGER) ||
    !Array.isArray(raw.records)
  ) {
    return { ok: false, error: "invalid EntityGetBatchResponse" };
  }
  const records: EntityRecord[] = [];
  for (const item of raw.records) {
    const record = parseEntityRecord(item);
    if (!record.ok) return record;
    records.push(record.value);
  }
  return { ok: true, value: { project_id: raw.project_id, rev: raw.rev, records } };
}
