import {
  NUMBER_RANGE,
  isNumberKind,
  parseDerivedValue,
  parseFieldAvailability,
  parseMemberCapabilities,
  parseWireField,
} from "../ipc/contracts";
import type {
  CapabilityDescriptor,
  DerivedListItem,
  DerivedValue,
  EnableStorageAction,
  EntitySchema,
  FieldAvailability,
  FieldDescriptor,
  FieldLimit,
  FieldValue,
  MemberCapabilities,
  MemberSchema,
  ParseResult,
  ScaledIntSpec,
  ScaledIntValue,
  ValueOrigin,
} from "../ipc/types";

export { isNumberKind, NUMBER_RANGE, parseWireField };
export type {
  DerivedListItem,
  DerivedValue,
  EnableStorageAction,
  FieldAvailability,
  FieldValue,
  ScaledIntValue,
  ValueOrigin,
};

export type EntityRecord = {
  readonly schema_id: string;
  readonly id: string;
  readonly fields: Readonly<Record<string, FieldValue>>;
  /** What the record list calls it, when the reply says. */
  readonly label?: string;
};
/** One record with the names behind its numbers and the limits it adds to its schema's. */
export type RecordDetail = {
  readonly record: EntityRecord;
  readonly names: Readonly<Record<string, string>>;
  readonly limits: Readonly<Record<string, FieldLimit>>;
  readonly availability?: Readonly<Record<string, FieldAvailability>>;
  readonly derived?: readonly DerivedValue[];
  readonly member_capabilities?: MemberCapabilities;
};
export type InspectorDraft = {
  readonly baseline: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly dirtyFields: ReadonlySet<string>;
};
export type EditCapability = { readonly editable: boolean; readonly reason: string | null };

const MAX_POINTER = 4294967295;
const PTR_RE = /^(?:0x)?([0-9a-fA-F]{1,8})$/;
const HEX_RE = /^[0-9a-fA-F]*$/;
export const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isWhole = (v: unknown): v is number => Number.isSafeInteger(v);
const inRange = (v: unknown, max: number, min = 0): v is number =>
  isWhole(v) && v >= min && v <= max;
export const isCount = (v: unknown): v is number => inRange(v, Number.MAX_SAFE_INTEGER);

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
  if (!isNumberKind(k)) return null;
  const { min, max } = NUMBER_RANGE[k];
  return {
    min: Math.max(min, f.constraints.min ?? min),
    max: Math.min(max, f.constraints.max ?? max),
  };
};

/** The field as this record allows it: the record's own limit replaces the schema's. */
export const withLimit = (f: FieldDescriptor, limit?: FieldLimit): FieldDescriptor =>
  limit
    ? {
        ...f,
        constraints: {
          ...f.constraints,
          min: limit.min ?? f.constraints.min,
          max: limit.max ?? f.constraints.max,
        },
      }
    : f;

export const scaledRawToDisplay = (raw: number, spec: ScaledIntSpec): number | null => {
  if (!isWhole(raw) || raw < 0 || raw > spec.raw_max || spec.raw_max <= 0) return null;
  return Number((BigInt(raw) * BigInt(spec.display_max)) / BigInt(spec.raw_max));
};

export const scaledDisplayToRaw = (display: number, spec: ScaledIntSpec): number =>
  Number(
    (BigInt(display) * BigInt(spec.raw_max) + BigInt(spec.display_max) - 1n) /
      BigInt(spec.display_max),
  );

function scaledValuesEqual(a: ScaledIntValue, b: ScaledIntValue): boolean {
  const [ad, ar] = [a.display ?? null, a.raw ?? null];
  const [bd, br] = [b.display ?? null, b.raw ?? null];
  if (ar !== null && br !== null) {
    return ad !== null && bd !== null ? ar === br && ad === bd : ar === br;
  }
  return ad !== null && bd !== null && ad === bd;
}

export function fieldValuesEqual(a?: FieldValue, b?: FieldValue): boolean {
  if (!a || !b || a.kind !== b.kind) return false;
  if (a.kind === "bytes" && b.kind === "bytes") {
    return a.value.length === b.value.length && a.value.every((v, i) => v === b.value[i]);
  }
  if (a.kind === "scaled_int" && b.kind === "scaled_int") {
    return scaledValuesEqual(a.value, b.value);
  }
  if (a.kind === "list" && b.kind === "list") {
    return (
      a.value.length === b.value.length && a.value.every((v, i) => fieldValuesEqual(v, b.value[i]))
    );
  }
  return a.value === b.value;
}

export const createDraft = (r: EntityRecord): InspectorDraft => ({
  baseline: r.fields,
  values: { ...r.fields },
  dirtyFields: new Set(),
});

/** Dependent `can_be_stored` fields whose staged edits and errors drop when `field` reverts. */
export function dependentFieldsToClear(
  availability: Readonly<Record<string, FieldAvailability>> | undefined,
  field: string,
  value: FieldValue | undefined,
  baseline: Readonly<Record<string, FieldValue>>,
  schema?: EntitySchema,
): readonly string[] {
  if (!availability) return [];
  const clear = new Set<string>();
  for (const [depName, avail] of Object.entries(availability)) {
    const action = avail.state === "can_be_stored" ? avail.enable_action : null;
    if (
      action?.field === field &&
      !fieldValuesEqual(value, action.value) &&
      !Object.hasOwn(baseline, depName)
    ) {
      clear.add(depName);
      // Also clear added-slot siblings (e.g. party_2_held_item) absent from baseline availability.
      const memberSlot = schema?.fields.find((f) => f.name === depName)?.display?.member;
      if (schema && memberSlot != null) {
        const needle = `_${memberSlot}_`;
        if (depName.includes(needle)) {
          for (const sibling of schema.fields) {
            const sibSlot = sibling.display?.member;
            if (
              sibSlot != null &&
              sibSlot !== memberSlot &&
              !Object.hasOwn(baseline, sibling.name) &&
              depName.replace(needle, `_${sibSlot}_`) === sibling.name
            ) {
              clear.add(sibling.name);
            }
          }
        }
      }
    }
  }
  return [...clear];
}

function readOrderNumbers(val: FieldValue | undefined): readonly number[] | null {
  if (val?.kind !== "list") return null;
  const out: number[] = [];
  for (const item of val.value) {
    if (!isNumberKind(item.kind) || typeof item.value !== "number") return null;
    out.push(item.value);
  }
  return out;
}

/** Member fields whose slot moved or was removed when `order_field` changes. */
export function cleanMemberEditsOnOrderChange(
  schema: EntitySchema | undefined,
  field: string,
  prevOrderVal: FieldValue | undefined,
  nextOrderVal: FieldValue | undefined,
): readonly string[] {
  const orderField = schema?.members?.order_field;
  if (!schema || !orderField || field !== orderField) return [];
  const prevOrder = readOrderNumbers(prevOrderVal);
  const nextOrder = readOrderNumbers(nextOrderVal);
  if (!prevOrder || !nextOrder) return [];
  const sentinel = schema.members?.new_slot_sentinel ?? 255;
  const prevSentinels = prevOrder.filter((v) => v === sentinel).length;
  const nextSentinels = nextOrder.filter((v) => v === sentinel).length;
  const sentinelShrank = prevSentinels > 1 && nextSentinels < prevSentinels;
  const keptSlots = new Set<number>();
  const sharedLen = Math.min(prevOrder.length, nextOrder.length);
  for (let i = 0; i < sharedLen; i++) {
    if (prevOrder[i] === nextOrder[i] && !(sentinelShrank && prevOrder[i] === sentinel)) {
      keptSlots.add(i);
    }
  }
  return schema.fields
    .filter((f) => f.display?.member != null && !keptSlots.has(f.display.member))
    .map((f) => f.name);
}

function applyFieldCleanups(
  baseline: Readonly<Record<string, FieldValue>>,
  values: Record<string, FieldValue>,
  dirtyFields: Set<string>,
  name: string,
  val: FieldValue | undefined,
  prevOrderVal: FieldValue | undefined,
  availability?: Readonly<Record<string, FieldAvailability>>,
  schema?: EntitySchema,
) {
  for (const depName of dependentFieldsToClear(availability, name, val, baseline, schema)) {
    delete values[depName];
    dirtyFields.delete(depName);
  }
  if (schema?.members?.order_field === name) {
    for (const memberField of cleanMemberEditsOnOrderChange(schema, name, prevOrderVal, val)) {
      if (Object.hasOwn(baseline, memberField) && baseline[memberField] !== undefined) {
        values[memberField] = baseline[memberField];
      } else {
        delete values[memberField];
      }
      dirtyFields.delete(memberField);
    }
  }
}

export function isReplacementMemberField(
  schema: EntitySchema | undefined,
  values: Readonly<Record<string, FieldValue>>,
  name: string,
): boolean {
  const orderField = schema?.members?.order_field;
  if (!schema || !orderField) return false;
  const slot = schema.fields.find((f) => f.name === name)?.display?.member;
  if (slot == null) return false;
  const order = readOrderNumbers(values[orderField]);
  const sentinel = schema.members?.new_slot_sentinel ?? 255;
  return order !== null && order[slot] === sentinel;
}

export const updateDraftField = (
  d: InspectorDraft,
  name: string,
  val: FieldValue,
  availability?: Readonly<Record<string, FieldAvailability>>,
  schema?: EntitySchema,
): InspectorDraft => {
  const dirtyFields = new Set(d.dirtyFields);
  const values: Record<string, FieldValue> = { ...d.values, [name]: val };
  // Replacement slots don't share the removed member's baseline, so keep explicit edits.
  if (
    !isReplacementMemberField(schema, d.values, name) &&
    fieldValuesEqual(d.baseline[name], val)
  ) {
    dirtyFields.delete(name);
  } else {
    dirtyFields.add(name);
  }
  applyFieldCleanups(
    d.baseline,
    values,
    dirtyFields,
    name,
    val,
    d.values[name],
    availability,
    schema,
  );
  return { baseline: d.baseline, values, dirtyFields };
};

export const clearDraftField = (
  d: InspectorDraft,
  name: string,
  availability?: Readonly<Record<string, FieldAvailability>>,
  schema?: EntitySchema,
): InspectorDraft => {
  const dirtyFields = new Set(d.dirtyFields);
  const values: Record<string, FieldValue> = { ...d.values };
  if (Object.hasOwn(d.baseline, name) && d.baseline[name] !== undefined) {
    values[name] = d.baseline[name];
  } else {
    delete values[name];
  }
  dirtyFields.delete(name);
  applyFieldCleanups(
    d.baseline,
    values,
    dirtyFields,
    name,
    d.baseline[name],
    d.values[name],
    availability,
    schema,
  );
  return { baseline: d.baseline, values, dirtyFields };
};

export const discardDraft = (d: InspectorDraft): InspectorDraft => ({
  baseline: d.baseline,
  values: { ...d.baseline },
  dirtyFields: new Set(),
});

/** Its name in the record list, or its first text, or its kind and number. */
export function recordLabel(schema: EntitySchema | undefined, record: EntityRecord): string {
  const listed = record.label?.trim();
  if (listed) return listed;
  const named = schema?.fields.find((f) => f.field_type.kind === "text");
  const value = named && record.fields[named.name];
  const name = value?.kind === "text" ? value.value.trim() : "";
  return name || `${schema?.label ?? record.schema_id} ${record.id}`;
}

/**
 * Names for records shown together. Any that share one also get their numbers, and so do those in
 * `shared`, whose name another record in the game has.
 */
export function recordLabels(
  schemas: readonly EntitySchema[],
  records: readonly EntityRecord[],
  shared?: ReadonlySet<EntityRecord>,
): readonly string[] {
  const named = records.map((record) => {
    const schema = schemas.find((s) => s.id === record.schema_id);
    const number = `record ${record.id} in ${schema?.label ?? record.schema_id}`;
    return { label: recordLabel(schema, record), number, isShared: shared?.has(record) };
  });
  const uses = new Map<string, number>();
  for (const { label } of named) uses.set(label, (uses.get(label) ?? 0) + 1);
  return named.map(({ label, number, isShared }) =>
    isShared || (uses.get(label) ?? 0) > 1 ? `${label} (${number})` : label,
  );
}

export function validateFieldValue(
  f: FieldDescriptor,
  v?: FieldValue,
  base?: FieldValue,
  availability?: FieldAvailability,
): string | null {
  if (availability && availability.state !== "stored") {
    if (base && v && fieldValuesEqual(base, v)) return null;
    return availability.reason || "This can't be changed";
  }
  const ft = f.field_type;
  if (!v || v.kind !== ft.kind) return "This is the wrong kind of value";
  if (f.constraints.readonly && base)
    return fieldValuesEqual(base, v) ? null : "This can't be changed";
  if (isNumberKind(ft.kind)) {
    const b = resolveIntBounds(f);
    if (typeof v.value !== "number" || !Number.isSafeInteger(v.value))
      return "Must be a whole number";
    if (b && (v.value < b.min || v.value > b.max)) return `Must be ${b.min} to ${b.max}`;
  } else if (ft.kind === "text" && v.kind === "text" && v.value.length > ft.max_len) {
    return `Can have at most ${ft.max_len} characters`;
  } else if (ft.kind === "enum" && v.kind === "enum" && !ft.variants.includes(v.value)) {
    return "Choose one from the list";
  } else if (ft.kind === "entity_ref" && v.kind === "entity_ref" && !v.value.trim()) {
    return "Choose a record";
  } else if (ft.kind === "pointer" && v.kind === "pointer" && !inRange(v.value, MAX_POINTER)) {
    return "Must be an address, such as 0x08000000";
  } else if (ft.kind === "bytes" && v.kind === "bytes") {
    if (v.value.length !== ft.len) return `Needs ${ft.len} bytes`;
    if (v.value.some((x) => !inRange(x, 255))) return "Each byte must be 0 to 255";
  } else if (ft.kind === "scaled_int" && v.kind === "scaled_int") {
    if (base && fieldValuesEqual(base, v)) return null;
    const d = v.value.display ?? null;
    const r = v.value.raw ?? null;
    if (d === null && r === null) return "Must provide a display or raw value";
    if (r !== null && !inRange(r, ft.raw_max)) return `Raw value must be 0 to ${ft.raw_max}`;
    const effectiveDisplay = d ?? (r !== null ? scaledRawToDisplay(r, ft) : null);
    if (effectiveDisplay !== null) {
      const min = Math.max(0, f.constraints.min ?? 0);
      const max = Math.min(ft.display_max, f.constraints.max ?? ft.display_max);
      if (!inRange(effectiveDisplay, max, min)) return `Must be ${min} to ${max}`;
    }
    if (d !== null && r !== null && scaledRawToDisplay(r, ft) !== d) {
      return "Display and raw disagree; send only display";
    }
  } else if (ft.kind === "bitset" && v.kind === "bitset") {
    if (!inRange(v.value, MAX_POINTER)) return "Must be a whole number";
    const declaredMask = ft.bits.reduce((m, b) => (m | (1 << b.bit)) >>> 0, 0);
    const undeclaredDiff =
      base?.kind === "bitset"
        ? ((v.value ^ base.value) & ~declaredMask) >>> 0 !== 0
        : (v.value & ~declaredMask) >>> 0 !== 0;
    if (undeclaredDiff) return "Can't change undeclared flags";
    const selected = ft.bits.filter((b) => ((v.value >>> b.bit) & 1) === 1).length;
    if (ft.min_selected != null && selected < ft.min_selected) {
      return `Choose at least ${ft.min_selected}`;
    }
    if (ft.max_selected != null && selected > ft.max_selected) {
      return `Choose at most ${ft.max_selected}`;
    }
  } else if (ft.kind === "list" && v.kind === "list") {
    if (ft.item_type.kind === "list" || v.value.some((item) => item.kind === "list")) {
      return "Nested lists aren't allowed";
    }
    const empty = ft.empty_value ?? null;
    const nonEmpty = empty ? v.value.filter((item) => !fieldValuesEqual(item, empty)) : v.value;
    if (nonEmpty.length < ft.min_len) {
      return `Needs at least ${ft.min_len} ${ft.min_len === 1 ? "item" : "items"}`;
    }
    if (v.value.length > ft.max_len) {
      return `Can have at most ${ft.max_len} ${ft.max_len === 1 ? "item" : "items"}`;
    }
    if (ft.gapless && empty) {
      let seenEmpty = false;
      for (const item of v.value) {
        if (fieldValuesEqual(item, empty)) seenEmpty = true;
        else if (seenEmpty) return "Can't leave an empty slot before another item";
      }
    }
    if (ft.unique) {
      for (let i = 0; i < nonEmpty.length; i++) {
        for (let j = i + 1; j < nonEmpty.length; j++) {
          if (fieldValuesEqual(nonEmpty[i], nonEmpty[j])) return "Items must be distinct";
        }
      }
    }
    const itemDesc: FieldDescriptor = {
      name: f.name,
      label: f.label,
      field_type: ft.item_type,
      constraints: ft.item_constraints,
    };
    const baseItems = base?.kind === "list" ? base.value : undefined;
    const bitsetMask =
      ft.item_type.kind === "bitset"
        ? ft.item_type.bits.reduce((m, b) => (m | (1 << b.bit)) >>> 0, 0)
        : undefined;
    for (let i = 0; i < v.value.length; i += 1) {
      const item = v.value[i];
      if (!ft.gapless && empty && fieldValuesEqual(item, empty)) continue;
      if (baseItems?.some((b) => fieldValuesEqual(b, item))) continue;
      let itemBase = baseItems?.[i];
      if (ft.item_constraints.readonly && baseItems && !fieldValuesEqual(itemBase, item)) {
        const match = baseItems.find((b) => fieldValuesEqual(b, item));
        if (match) itemBase = match;
      }
      if (bitsetMask !== undefined && item?.kind === "bitset" && baseItems) {
        const itemUndec = (item.value & ~bitsetMask) >>> 0;
        const baseUndec =
          itemBase?.kind === "bitset" ? (itemBase.value & ~bitsetMask) >>> 0 : undefined;
        if (itemUndec !== baseUndec) {
          const match = baseItems.find(
            (b) => b.kind === "bitset" && (b.value & ~bitsetMask) >>> 0 === itemUndec,
          );
          if (match) itemBase = match;
          else if (itemUndec === 0) itemBase = undefined;
        }
      }
      const itemErr = validateFieldValue(itemDesc, item, itemBase);
      if (itemErr) return itemErr;
    }
  }
  return null;
}

/** Effective member count bounds combining static schema limits with dynamic record limits. */
export function resolveMemberCapacity(
  members: MemberSchema,
  limits: Readonly<Record<string, FieldLimit>> = {},
) {
  const countLimit = members.count_field ? limits[members.count_field] : undefined;
  return {
    minCount: Math.max(members.min_count, countLimit?.min ?? members.min_count),
    maxCount: Math.min(members.max_count, countLimit?.max ?? members.max_count),
    sentinel: members.new_slot_sentinel ?? 255,
    countLimit,
  };
}

function isEnabledByDraft(
  avail: FieldAvailability | undefined,
  values: Readonly<Record<string, FieldValue>>,
): boolean {
  return (
    avail?.state === "can_be_stored" &&
    avail.enable_action != null &&
    fieldValuesEqual(values[avail.enable_action.field], avail.enable_action.value)
  );
}

function baselineMemberCount(s: EntitySchema, d: InspectorDraft): number {
  const members = s.members;
  if (!members) return 0;
  const orderBase = members.order_field ? d.baseline[members.order_field] : undefined;
  if (orderBase?.kind === "list") return orderBase.value.length;
  const countBase = members.count_field ? d.baseline[members.count_field] : undefined;
  if (countBase && isNumberKind(countBase.kind) && typeof countBase.value === "number") {
    return countBase.value;
  }
  let maxSlot = -1;
  for (const f of s.fields) {
    const slot = f.display?.member;
    if (slot != null && Object.hasOwn(d.baseline, f.name) && slot > maxSlot) maxSlot = slot;
  }
  return maxSlot + 1;
}

/** Effective member mutation capabilities combining schema defaults with per-record overrides. */
export function resolveMemberCapabilities(members: MemberSchema, override?: MemberCapabilities) {
  return {
    canAdd: override ? override.can_add : Boolean(members.can_add),
    canRemove: override ? override.can_remove : Boolean(members.can_remove),
    canReorder: override ? override.can_reorder : Boolean(members.can_reorder),
    resizeReason: override?.resize_reason ?? members.resize_reason ?? null,
  };
}

function validateMemberOrder(
  s: EntitySchema,
  d: InspectorDraft,
  limits: Readonly<Record<string, FieldLimit>>,
  memberCapabilities?: MemberCapabilities,
): string | null {
  const members = s.members;
  const orderField = members?.order_field;
  if (!members || !orderField) return null;
  const value = d.values[orderField];
  const base = d.baseline[orderField];
  if (value === undefined || fieldValuesEqual(base, value)) return null;
  if (value.kind !== "list") return "This is the wrong kind of value";

  const countField = members.count_field ?? null;
  if (
    countField &&
    d.values[countField] !== undefined &&
    !fieldValuesEqual(d.baseline[countField], d.values[countField])
  ) {
    return "Can't change member order and count at the same time";
  }

  const { minCount, maxCount, sentinel, countLimit } = resolveMemberCapacity(members, limits);
  const { canAdd, canRemove, canReorder, resizeReason } = resolveMemberCapabilities(
    members,
    memberCapabilities,
  );
  const baseCount = baselineMemberCount(s, d);
  const len = value.value.length;
  if (!canAdd && len > baseCount) {
    return resizeReason ?? "Can't add members";
  }
  if (!canRemove && len < baseCount) {
    return resizeReason ?? "Can't remove members";
  }
  const minLimitedByRecord = countLimit?.min != null && countLimit.min > members.min_count;
  if (len < minCount) {
    const msg = `Needs at least ${minCount} ${minCount === 1 ? "member" : "members"}`;
    return minLimitedByRecord && countLimit?.reason ? `${msg}. ${countLimit.reason}` : msg;
  }
  if (len > maxCount) {
    const msg = `Can have at most ${maxCount} ${maxCount === 1 ? "member" : "members"}`;
    return countLimit?.reason ? `${msg}. ${countLimit.reason}` : msg;
  }

  const seen = new Set<number>();
  let prevExisting = -1;
  for (const item of value.value) {
    if (item.kind !== "u8" || !inRange(item.value, 255)) return "Must be a whole number";
    if (item.value === sentinel) {
      if (!canAdd) return resizeReason ?? "Can't add members";
      continue;
    }
    if (item.value >= baseCount) return `Member slot ${item.value + 1} does not exist`;
    if (seen.has(item.value)) return "Member can't appear twice";
    if (!canReorder && item.value < prevExisting) return resizeReason ?? "Can't reorder members";
    seen.add(item.value);
    prevExisting = item.value;
  }
  if (!canRemove && seen.size < baseCount) {
    return resizeReason ?? "Can't remove members";
  }
  return null;
}

/** Values as they were loaded are never errors, even past a limit, so the rest can still save. */
export function validateDraft(
  s: EntitySchema,
  d: InspectorDraft,
  limits: Readonly<Record<string, FieldLimit>> = {},
  availability: Readonly<Record<string, FieldAvailability>> = {},
  memberCapabilities?: MemberCapabilities,
): Readonly<Record<string, string>> {
  const out: Record<string, string> = {};
  for (const f of s.fields) {
    const value = d.values[f.name];
    const base = d.baseline[f.name];
    if (value === undefined && base === undefined) continue;
    if (fieldValuesEqual(base, value)) continue;
    const limit = limits[f.name];
    const avail = isEnabledByDraft(availability[f.name], d.values)
      ? undefined
      : availability[f.name];
    const err = validateFieldValue(withLimit(f, limit), value, base, avail);
    if (err) out[f.name] = limit?.reason ? `${err}. ${limit.reason}` : err;
  }
  const orderField = s.members?.order_field;
  if (orderField && !out[orderField]) {
    const orderErr = validateMemberOrder(s, d, limits, memberCapabilities);
    if (orderErr) out[orderField] = orderErr;
  }
  return out;
}

export function buildChangedFields(
  s: EntitySchema,
  d: InspectorDraft,
  availability: Readonly<Record<string, FieldAvailability>> = {},
): Readonly<Record<string, FieldValue>> {
  const fields: Record<string, FieldValue> = {};
  for (const f of s.fields) {
    const v = d.values[f.name];
    const avail = availability[f.name];
    if (
      !f.constraints.readonly &&
      (!avail || avail.state === "stored" || isEnabledByDraft(avail, d.values)) &&
      d.dirtyFields.has(f.name) &&
      v &&
      (!fieldValuesEqual(d.baseline[f.name], v) || isReplacementMemberField(s, d.values, f.name))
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
    : { editable: false, reason: cap?.reason ?? "Cartridge can only read this game's records" };
};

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

export const withListedName = (record: EntityRecord, label: unknown): EntityRecord =>
  typeof label === "string" ? { ...record, label } : record;

function parseFieldNames(raw: unknown): ParseResult<Readonly<Record<string, string>>> {
  if (!isObj(raw)) return { ok: false, error: "invalid record" };
  const names: Record<string, string> = {};
  for (const [field, name] of Object.entries(raw)) {
    if (typeof name !== "string") return { ok: false, error: `invalid name for ${field}` };
    names[field] = name;
  }
  return { ok: true, value: names };
}

const isLimitEnd = (v: unknown): v is number | null => v === null || isWhole(v);

/** Names and limits are optional: a reply without them still opens as plain numbers. */
export function parseRecordDetail(raw: unknown): ParseResult<RecordDetail> {
  if (!isObj(raw)) return { ok: false, error: "invalid record" };
  const record = parseEntityRecord(raw.record);
  if (!record.ok) return record;
  const { names: rawNames = {}, limits: rawLimits = {} } = raw;
  if (!isObj(rawLimits)) return { ok: false, error: "invalid record" };
  const names = parseFieldNames(rawNames);
  if (!names.ok) return names;
  const limits: Record<string, FieldLimit> = {};
  for (const [field, limit] of Object.entries(rawLimits)) {
    if (
      !isObj(limit) ||
      !isLimitEnd(limit.min) ||
      !isLimitEnd(limit.max) ||
      !(limit.reason === null || typeof limit.reason === "string")
    )
      return { ok: false, error: `invalid limit for ${field}` };
    limits[field] = { min: limit.min, max: limit.max, reason: limit.reason };
  }
  let availability: Readonly<Record<string, FieldAvailability>> | undefined;
  if (raw.availability !== undefined && raw.availability !== null) {
    if (!isObj(raw.availability)) return { ok: false, error: "invalid availability" };
    const parsedAvail: Record<string, FieldAvailability> = {};
    for (const [field, entry] of Object.entries(raw.availability)) {
      const p = parseFieldAvailability(entry);
      if (!p.ok) return p;
      parsedAvail[field] = p.value;
    }
    availability = parsedAvail;
  }
  let derived: readonly DerivedValue[] | undefined;
  if (raw.derived !== undefined && raw.derived !== null) {
    if (!Array.isArray(raw.derived)) return { ok: false, error: "invalid derived" };
    const parsedDerived: DerivedValue[] = [];
    for (const item of raw.derived) {
      const p = parseDerivedValue(item);
      if (!p.ok) return p;
      parsedDerived.push(p.value);
    }
    derived = parsedDerived;
  }
  let member_capabilities: MemberCapabilities | undefined;
  if (raw.member_capabilities !== undefined && raw.member_capabilities !== null) {
    const p = parseMemberCapabilities(raw.member_capabilities);
    if (!p.ok) return p;
    member_capabilities = p.value;
  }
  return {
    ok: true,
    value: {
      record: record.value,
      names: names.value,
      limits,
      ...(availability !== undefined ? { availability } : {}),
      ...(derived !== undefined ? { derived } : {}),
      ...(member_capabilities !== undefined ? { member_capabilities } : {}),
    },
  };
}

export function parseEntityGetResponse(
  raw: unknown,
): ParseResult<{ readonly project_id: string; readonly rev: number } & RecordDetail> {
  if (
    !isObj(raw) ||
    typeof raw.project_id !== "string" ||
    !raw.project_id.trim() ||
    !isCount(raw.rev)
  ) {
    return { ok: false, error: "invalid EntityGetResponse" };
  }
  const detail = parseRecordDetail(raw);
  if (!detail.ok) return detail;
  return { ok: true, value: { project_id: raw.project_id, rev: raw.rev, ...detail.value } };
}

export function parseEntityGetBatchResponse(raw: unknown): ParseResult<{
  readonly project_id: string;
  readonly rev: number;
  readonly records: readonly EntityRecord[];
  /** In record order. Empty when the reply has no names. */
  readonly names: readonly Readonly<Record<string, string>>[];
}> {
  if (
    !isObj(raw) ||
    typeof raw.project_id !== "string" ||
    !raw.project_id.trim() ||
    !isCount(raw.rev) ||
    !Array.isArray(raw.records)
  ) {
    return { ok: false, error: "invalid EntityGetBatchResponse" };
  }
  const { labels = [] } = raw;
  if (!Array.isArray(labels)) return { ok: false, error: "invalid labels" };
  const records: EntityRecord[] = [];
  for (const [i, item] of raw.records.entries()) {
    const record = parseEntityRecord(item);
    if (!record.ok) return record;
    records.push(withListedName(record.value, labels[i]));
  }
  const { names: rawNames = [] } = raw;
  if (!Array.isArray(rawNames) || (rawNames.length > 0 && rawNames.length !== records.length))
    return { ok: false, error: "invalid names" };
  const names: Readonly<Record<string, string>>[] = [];
  for (const item of rawNames) {
    const parsed = parseFieldNames(item);
    if (!parsed.ok) return parsed;
    names.push(parsed.value);
  }
  return { ok: true, value: { project_id: raw.project_id, rev: raw.rev, records, names } };
}
