import type {
  AgentRegistration,
  AgentStatus,
  AgentTestResult,
  AgentTurnReply,
  AuthoringDiagnostic,
  AuthoringReconcileResponse,
  BitFlagSpec,
  CapabilityDescriptor,
  CapabilityKind,
  ChatUsage,
  CheckpointKind,
  CheckpointListResponse,
  CheckpointPinnedEvent,
  CheckpointRecord,
  CliAgent,
  CliKind,
  CliModel,
  CliState,
  CommandMeta,
  DerivedListItem,
  DerivedValue,
  Effort,
  EnableStorageAction,
  EntitySchema,
  EntitySchemasResponse,
  EntitySearchResponse,
  EntitySummary,
  ErrorPayload,
  ExportedPatch,
  FieldAvailability,
  FieldConstraints,
  FieldDescriptor,
  FieldDisplay,
  FieldType,
  FieldValue,
  IntStorage,
  LayerSummary,
  LocalModel,
  McpConnection,
  MemberCapabilities,
  MemberSchema,
  ModelList,
  NumberKind,
  OutsideAgent,
  ParseResult,
  PlanLimit,
  PlanUsage,
  PlannedOperation,
  ProjectListItem,
  ProjectSnapshot,
  ProjectSummary,
  ProposalSummary,
  ProviderKind,
  RecordRef,
  RiskLevel,
  RomHeader,
  RomLibraryEntry,
  RomProbeResult,
  SchemaOperation,
  StudioEvent,
  ValueOrigin,
  VersionName,
} from "./types";

export * from "./types";

const CAPABILITY_KINDS: ReadonlySet<string> = new Set<CapabilityKind>([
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
]);

const RISK_LEVELS: ReadonlySet<string> = new Set<RiskLevel>([
  "read_only",
  "stage_proposal",
  "commit_mutation",
  "control",
]);

const ok = <T>(value: T): ParseResult<T> => ({ ok: true, value });
const fail = (error: string): ParseResult<never> => ({ ok: false, error });

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isNonEmpty = (v: unknown): v is string => typeof v === "string" && v.trim().length > 0;
const isNonNegInt = (v: unknown): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
const isSafeInt = (v: unknown): v is number => typeof v === "number" && Number.isSafeInteger(v);
const isNullableStr = (v: unknown): v is string | null => v === null || typeof v === "string";
const isCapKind = (v: unknown): v is CapabilityKind =>
  typeof v === "string" && CAPABILITY_KINDS.has(v);
const isRisk = (v: unknown): v is RiskLevel => typeof v === "string" && RISK_LEVELS.has(v);
const isCheckpointKind = (v: unknown): v is CheckpointKind => v === "manual" || v === "auto";

function parseArray<T>(
  raw: unknown,
  label: string,
  itemParser: (item: unknown) => ParseResult<T>,
): ParseResult<readonly T[]> {
  if (!Array.isArray(raw)) return fail(`${label} must be an array`);
  const out: T[] = [];
  for (const item of raw) {
    const parsed = itemParser(item);
    if (!parsed.ok) return parsed;
    out.push(parsed.value);
  }
  return ok(out);
}

function parseTexts(raw: unknown, label: string): ParseResult<Readonly<Record<string, string>>> {
  if (!isRecord(raw)) return fail(`${label} must be an object`);
  const texts: Record<string, string> = {};
  for (const [key, text] of Object.entries(raw)) {
    if (typeof text !== "string") return fail(`invalid ${label}`);
    texts[key] = text;
  }
  return ok(texts);
}

function parseDiagnostic(raw: unknown): ParseResult<AuthoringDiagnostic> {
  if (!isRecord(raw) || !isNonEmpty(raw.code) || typeof raw.message !== "string")
    return fail("invalid AuthoringDiagnostic");
  const { code, severity, message, resource_ref, field_path, suggested_fix } = raw;
  if (severity !== "error" && severity !== "warning" && severity !== "info")
    return fail("invalid AuthoringDiagnostic.severity");
  if (!isNullableStr(resource_ref) || !isNullableStr(field_path) || !isNullableStr(suggested_fix))
    return fail("invalid AuthoringDiagnostic");
  const constraints = parseTexts(raw.constraints ?? {}, "AuthoringDiagnostic.constraints");
  if (!constraints.ok) return constraints;
  return ok({
    ...{ code, severity, resource_ref, field_path, message },
    constraints: constraints.value,
    suggested_fix,
  });
}

export function parseErrorPayload(raw: unknown): ErrorPayload {
  if (isRecord(raw) && isNonEmpty(raw.code) && typeof raw.message === "string") {
    const { code, message } = raw;
    const found = parseArray(raw.diagnostics, "diagnostics", parseDiagnostic);
    return found.ok ? { code, message, diagnostics: found.value } : { code, message };
  }
  if (raw instanceof Error) {
    return { code: "IPC_ERROR", message: raw.message || "IPC request failed" };
  }
  if (typeof raw === "string" && raw.trim().length > 0) {
    return { code: "IPC_ERROR", message: raw };
  }
  return { code: "UNKNOWN_ERROR", message: "Unknown IPC error" };
}

export function parseStudioEvent(raw: unknown): ParseResult<StudioEvent> {
  if (!isRecord(raw)) return fail("StudioEvent must be an object");
  if (!isNonNegInt(raw.seq)) return fail("StudioEvent.seq must be a non-negative integer");
  if (!isNonEmpty(raw.project_id)) return fail("StudioEvent.project_id must be non-empty");
  if (!isNonEmpty(raw.kind)) return fail("StudioEvent.kind must be non-empty");
  if (!isNonNegInt(raw.timestamp_ms)) return fail("StudioEvent.timestamp_ms must be non-negative");
  return ok({
    seq: raw.seq,
    project_id: raw.project_id,
    kind: raw.kind,
    payload: raw.payload ?? null,
    timestamp_ms: raw.timestamp_ms,
  });
}

function parseCapability(raw: unknown): ParseResult<CapabilityDescriptor> {
  if (
    !isRecord(raw) ||
    !isCapKind(raw.kind) ||
    typeof raw.available !== "boolean" ||
    !isNullableStr(raw.reason)
  ) {
    return fail("invalid CapabilityDescriptor");
  }
  return ok({ kind: raw.kind, available: raw.available, reason: raw.reason });
}

function parseProjectSummary(raw: unknown): ParseResult<ProjectSummary> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.id) ||
    typeof raw.title !== "string" ||
    typeof raw.base_blob_sha256 !== "string" ||
    !isNonNegInt(raw.head_rev) ||
    !isSafeInt(raw.created_at)
  ) {
    return fail("invalid ProjectSummary");
  }
  return ok({
    id: raw.id,
    title: raw.title,
    base_blob_sha256: raw.base_blob_sha256,
    head_rev: raw.head_rev,
    created_at: raw.created_at,
  });
}

export function parseMcpConnection(raw: unknown): ParseResult<McpConnection> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.url) ||
    !isNonEmpty(raw.manifest_path) ||
    !isNullableStr(raw.shim_path)
  ) {
    return fail("invalid McpConnection");
  }
  return ok({ url: raw.url, manifestPath: raw.manifest_path, shimPath: raw.shim_path });
}

const isOutsideAgentId = (v: unknown): v is OutsideAgent["id"] =>
  v === "claude" || v === "codex" || v === "agy";
const isRegistration = (v: unknown): v is AgentRegistration =>
  v === "none" || v === "current" || v === "outdated" || v === "disabled" || v === "unreadable";

export function parseOutsideAgent(raw: unknown): ParseResult<OutsideAgent> {
  if (
    !isRecord(raw) ||
    !isOutsideAgentId(raw.id) ||
    typeof raw.installed !== "boolean" ||
    !isRegistration(raw.registration)
  ) {
    return fail("invalid OutsideAgent");
  }
  return ok({ id: raw.id, installed: raw.installed, registration: raw.registration });
}

export function parseOutsideAgents(raw: unknown): ParseResult<readonly OutsideAgent[]> {
  return parseArray(raw, "outside agents", parseOutsideAgent);
}

export interface ProjectListPage {
  readonly items: readonly ProjectSummary[];
  readonly nextOffset: number | null;
}

export function parseProjectListPage(raw: unknown): ParseResult<ProjectListPage> {
  if (Array.isArray(raw)) {
    const items = parseArray(raw, "projects", parseProjectSummary);
    return items.ok ? ok({ items: items.value, nextOffset: null }) : items;
  }
  if (!isRecord(raw)) return fail("projects must be an array or paginated object");
  const items = parseArray(raw.items, "projects", parseProjectSummary);
  if (!items.ok) return items;
  const next = raw.next_offset;
  if (next !== undefined && next !== null && !isNonNegInt(next)) {
    return fail("projects.next_offset must be a non-negative integer or null");
  }
  return ok({ items: items.value, nextOffset: next ?? null });
}

export function parseProjectList(raw: unknown): ParseResult<readonly ProjectSummary[]> {
  const page = parseProjectListPage(raw);
  return page.ok ? ok(page.value.items) : page;
}

function parseRomHeader(raw: unknown): ParseResult<RomHeader> {
  if (
    !isRecord(raw) ||
    typeof raw.platform_id !== "string" ||
    typeof raw.title !== "string" ||
    typeof raw.game_code !== "string" ||
    typeof raw.maker_code !== "string" ||
    !isNonNegInt(raw.version) ||
    typeof raw.header_checksum_valid !== "boolean" ||
    !isNonNegInt(raw.rom_size) ||
    typeof raw.sha256 !== "string"
  ) {
    return fail("invalid RomHeader");
  }
  return ok({
    platform_id: raw.platform_id,
    title: raw.title,
    game_code: raw.game_code,
    maker_code: raw.maker_code,
    version: raw.version,
    header_checksum_valid: raw.header_checksum_valid,
    rom_size: raw.rom_size,
    sha256: raw.sha256,
  });
}

function parseLayerSummary(raw: Record<string, unknown>): ParseResult<LayerSummary> {
  const layer = raw.layer;
  if (layer !== 1 && layer !== 2) return fail("layer must be 1 or 2");
  if (!isNullableStr(raw.profile_id) || !isNullableStr(raw.profile_title)) {
    return fail("invalid LayerSummary profile fields");
  }
  if (!isNullableStr(raw.downgrade_reason)) return fail("invalid LayerSummary downgrade_reason");
  return ok({
    layer,
    profile_id: raw.profile_id,
    profile_title: raw.profile_title,
    downgrade_reason: raw.downgrade_reason,
  });
}

function parseProjectListItem(raw: unknown): ParseResult<ProjectListItem> {
  const base = parseProjectSummary(raw);
  if (!base.ok || !isRecord(raw)) return base.ok ? fail("invalid ProjectListItem") : base;
  const header = raw.header == null ? ok(null) : parseRomHeader(raw.header);
  if (!header.ok) return header;
  const summary = parseLayerSummary(raw);
  if (!summary.ok) return summary;
  return ok({ ...base.value, header: header.value, ...summary.value });
}

function parseRomLibraryEntry(raw: unknown): ParseResult<RomLibraryEntry> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.base_blob_sha256) ||
    !isNonNegInt(raw.project_count) ||
    !isSafeInt(raw.latest_created_at)
  ) {
    return fail("invalid RomLibraryEntry");
  }
  const header = raw.header == null ? ok(null) : parseRomHeader(raw.header);
  if (!header.ok) return header;
  const summary = parseLayerSummary(raw);
  if (!summary.ok) return summary;
  return ok({
    base_blob_sha256: raw.base_blob_sha256,
    project_count: raw.project_count,
    latest_created_at: raw.latest_created_at,
    header: header.value,
    ...summary.value,
  });
}

export interface PagedResult<T> {
  readonly items: readonly T[];
  readonly nextOffset: number | null;
}

function parsePaged<T>(
  raw: unknown,
  label: string,
  itemParser: (item: unknown) => ParseResult<T>,
): ParseResult<PagedResult<T>> {
  if (Array.isArray(raw)) {
    const items = parseArray(raw, label, itemParser);
    return items.ok ? ok({ items: items.value, nextOffset: null }) : items;
  }
  if (!isRecord(raw)) return fail(`${label} must be an array or paginated object`);
  const items = parseArray(raw.items, label, itemParser);
  if (!items.ok) return items;
  const next = raw.next_offset;
  if (next !== undefined && next !== null && !isNonNegInt(next)) {
    return fail(`${label}.next_offset must be a non-negative integer or null`);
  }
  return ok({ items: items.value, nextOffset: next ?? null });
}

export function parseLibraryProjectListPage(
  raw: unknown,
): ParseResult<PagedResult<ProjectListItem>> {
  return parsePaged(raw, "projects", parseProjectListItem);
}

export function parseRomLibraryPage(raw: unknown): ParseResult<PagedResult<RomLibraryEntry>> {
  return parsePaged(raw, "rom_library", parseRomLibraryEntry);
}

export function parseRomProbeResult(raw: unknown): ParseResult<RomProbeResult> {
  if (!isRecord(raw)) return fail("invalid RomProbeResult");
  const header = parseRomHeader(raw.header);
  if (!header.ok) return header;
  const summary = parseLayerSummary(raw);
  if (!summary.ok) return summary;
  const caps = parseArray(raw.capabilities, "capabilities", parseCapability);
  if (!caps.ok) return caps;
  return ok({ header: header.value, ...summary.value, capabilities: caps.value });
}

export function parseProjectSnapshot(raw: unknown): ParseResult<ProjectSnapshot> {
  if (!isRecord(raw)) return fail("invalid ProjectSnapshot");
  const project = parseProjectSummary(raw.project);
  if (!project.ok) return project;
  const header = parseRomHeader(raw.header);
  if (!header.ok) return header;
  if (typeof raw.head_blob_sha256 !== "string") return fail("invalid ProjectSnapshot fields");
  const caps = parseArray(raw.capabilities, "capabilities", parseCapability);
  if (!caps.ok) return caps;
  return ok({
    project: project.value,
    header: header.value,
    head_blob_sha256: raw.head_blob_sha256,
    capabilities: caps.value,
  });
}

export function parseExportedPatch(raw: unknown): ParseResult<ExportedPatch> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.project_id) ||
    !isNonNegInt(raw.target_rev) ||
    !isNonEmpty(raw.target_sha256) ||
    !isNonEmpty(raw.path) ||
    !isNonNegInt(raw.size)
  ) {
    return fail("invalid ExportedPatch");
  }
  return ok({
    project_id: raw.project_id,
    target_rev: raw.target_rev,
    target_sha256: raw.target_sha256,
    path: raw.path,
    size: raw.size,
  });
}

/** What each kind of number can hold. */
export const NUMBER_RANGE: Readonly<
  Record<NumberKind, { readonly min: number; readonly max: number }>
> = {
  u8: { min: 0, max: 255 },
  u16: { min: 0, max: 65535 },
  u32: { min: 0, max: 4294967295 },
  i8: { min: -128, max: 127 },
  i16: { min: -32768, max: 32767 },
  i32: { min: -2147483648, max: 2147483647 },
};

const MAX_U32 = 4294967295;
const STORAGE_MAX: Readonly<Record<IntStorage, number>> = { u8: 255, u16: 65535, u32: MAX_U32 };
export const isNumberKind = (kind: string): kind is NumberKind => Object.hasOwn(NUMBER_RANGE, kind);
const isIntStorage = (v: unknown): v is IntStorage => v === "u8" || v === "u16" || v === "u32";
const inIntRange = (v: unknown, max: number, min = 0): v is number =>
  isSafeInt(v) && v >= min && v <= max;

export function parseWireField(raw: unknown, depth = 0): ParseResult<FieldValue> {
  if (!isRecord(raw) || typeof raw.kind !== "string") return fail("invalid FieldValue");
  if (isNumberKind(raw.kind) || raw.kind === "pointer") {
    const { min, max } = raw.kind === "pointer" ? { min: 0, max: MAX_U32 } : NUMBER_RANGE[raw.kind];
    return inIntRange(raw.value, max, min)
      ? ok({ kind: raw.kind, value: raw.value })
      : fail(`invalid ${raw.kind}`);
  }
  if (raw.kind === "bool" && typeof raw.value === "boolean") {
    return ok({ kind: "bool", value: raw.value });
  }
  if (
    (raw.kind === "text" || raw.kind === "enum" || raw.kind === "entity_ref") &&
    typeof raw.value === "string"
  ) {
    return ok({ kind: raw.kind, value: raw.value });
  }
  if (
    raw.kind === "bytes" &&
    Array.isArray(raw.value) &&
    raw.value.every((n) => inIntRange(n, 255))
  ) {
    return ok({ kind: "bytes", value: raw.value });
  }
  if (raw.kind === "scaled_int") {
    if (!isRecord(raw.value)) return fail("invalid scaled_int");
    for (const k of Object.keys(raw.value)) {
      if (k !== "display" && k !== "raw") return fail("invalid scaled_int");
    }
    const { display, raw: rawVal } = raw.value;
    if (display !== undefined && display !== null && !inIntRange(display, MAX_U32)) {
      return fail("invalid scaled_int");
    }
    if (rawVal !== undefined && rawVal !== null && !inIntRange(rawVal, MAX_U32)) {
      return fail("invalid scaled_int");
    }
    if ((display ?? null) === null && (rawVal ?? null) === null) return fail("invalid scaled_int");
    return ok({
      kind: "scaled_int",
      value: {
        ...(display !== undefined ? { display } : {}),
        ...(rawVal !== undefined ? { raw: rawVal } : {}),
      },
    });
  }
  if (raw.kind === "bitset") {
    return inIntRange(raw.value, MAX_U32)
      ? ok({ kind: "bitset", value: raw.value })
      : fail("invalid bitset");
  }
  if (raw.kind === "list") {
    if (depth >= 1) return fail("nested list FieldValue is not allowed");
    if (!Array.isArray(raw.value)) return fail("invalid list");
    const items: FieldValue[] = [];
    for (const item of raw.value) {
      const parsed = parseWireField(item, depth + 1);
      if (!parsed.ok) return parsed;
      items.push(parsed.value);
    }
    return ok({ kind: "list", value: items });
  }
  return fail(`invalid ${raw.kind}`);
}

function parseConstraints(raw: unknown): ParseResult<FieldConstraints> {
  if (!isRecord(raw) || typeof raw.readonly !== "boolean") return fail("invalid FieldConstraints");
  const min = raw.min === undefined || raw.min === null ? null : raw.min;
  const max = raw.max === undefined || raw.max === null ? null : raw.max;
  if ((min !== null && !isSafeInt(min)) || (max !== null && !isSafeInt(max))) {
    return fail("invalid FieldConstraints");
  }
  return ok({ min, max, readonly: raw.readonly });
}

function parseBitFlag(raw: unknown): ParseResult<BitFlagSpec> {
  if (!isRecord(raw) || !inIntRange(raw.bit, 31) || !isNonEmpty(raw.label)) {
    return fail("invalid BitFlagSpec");
  }
  if (raw.description !== undefined && !isNullableStr(raw.description)) {
    return fail("invalid BitFlagSpec");
  }
  return ok({
    bit: raw.bit,
    label: raw.label,
    ...(raw.description !== undefined ? { description: raw.description } : {}),
  });
}

function parseFieldType(raw: unknown, depth = 0): ParseResult<FieldType> {
  if (!isRecord(raw) || typeof raw.kind !== "string") return fail("invalid FieldType");
  switch (raw.kind) {
    case "u8":
    case "u16":
    case "u32":
    case "i8":
    case "i16":
    case "i32":
    case "bool":
    case "pointer":
      return ok({ kind: raw.kind });
    case "text":
      return isNonNegInt(raw.max_len)
        ? ok({ kind: "text", max_len: raw.max_len })
        : fail("invalid text FieldType");
    case "bytes":
      return isNonNegInt(raw.len)
        ? ok({ kind: "bytes", len: raw.len })
        : fail("invalid bytes FieldType");
    case "enum":
      return Array.isArray(raw.variants) && raw.variants.every((v) => typeof v === "string")
        ? ok({ kind: "enum", variants: raw.variants })
        : fail("invalid enum FieldType");
    case "entity_ref":
      return isNonEmpty(raw.target_schema)
        ? ok({ kind: "entity_ref", target_schema: raw.target_schema })
        : fail("invalid entity_ref FieldType");
    case "scaled_int": {
      if (!isIntStorage(raw.storage)) return fail("invalid scaled_int FieldType");
      const storageMax = STORAGE_MAX[raw.storage];
      if (!inIntRange(raw.raw_max, storageMax, 1)) return fail("invalid scaled_int FieldType");
      if (!inIntRange(raw.display_max, raw.raw_max, 1)) return fail("invalid scaled_int FieldType");
      return ok({
        kind: "scaled_int",
        storage: raw.storage,
        raw_max: raw.raw_max,
        display_max: raw.display_max,
      });
    }
    case "bitset": {
      const bits = parseArray(raw.bits, "bitset.bits", parseBitFlag);
      if (!bits.ok) return bits;
      const seen = new Set<number>();
      for (const flag of bits.value) {
        if (seen.has(flag.bit)) return fail("duplicate bit in bitset FieldType");
        seen.add(flag.bit);
      }
      const { min_selected, max_selected } = raw;
      if (
        min_selected !== undefined &&
        min_selected !== null &&
        !inIntRange(min_selected, bits.value.length)
      ) {
        return fail("invalid bitset min_selected");
      }
      if (
        max_selected !== undefined &&
        max_selected !== null &&
        !inIntRange(max_selected, bits.value.length)
      ) {
        return fail("invalid bitset max_selected");
      }
      if (
        typeof min_selected === "number" &&
        typeof max_selected === "number" &&
        min_selected > max_selected
      ) {
        return fail("invalid bitset selection range");
      }
      return ok({
        kind: "bitset",
        bits: bits.value,
        ...(min_selected !== undefined ? { min_selected } : {}),
        ...(max_selected !== undefined ? { max_selected } : {}),
      });
    }
    case "list": {
      if (depth >= 1) return fail("nested list FieldType is not allowed");
      const itemType = parseFieldType(raw.item_type, depth + 1);
      if (!itemType.ok) return itemType;
      const itemConstraints = parseConstraints(raw.item_constraints);
      if (!itemConstraints.ok) return itemConstraints;
      if (!isNonNegInt(raw.min_len) || !isNonNegInt(raw.max_len) || raw.min_len > raw.max_len) {
        return fail("invalid list FieldType");
      }
      let emptyValue: FieldValue | null | undefined;
      if (raw.empty_value !== undefined) {
        if (raw.empty_value === null) emptyValue = null;
        else {
          const ev = parseWireField(raw.empty_value, depth + 1);
          if (!ev.ok) return ev;
          emptyValue = ev.value;
        }
      }
      if (raw.gapless !== undefined && typeof raw.gapless !== "boolean") {
        return fail("invalid list gapless");
      }
      if (raw.unique !== undefined && typeof raw.unique !== "boolean") {
        return fail("invalid list unique");
      }
      return ok({
        kind: "list",
        item_type: itemType.value,
        item_constraints: itemConstraints.value,
        min_len: raw.min_len,
        max_len: raw.max_len,
        ...(emptyValue !== undefined ? { empty_value: emptyValue } : {}),
        ...(raw.gapless !== undefined ? { gapless: raw.gapless } : {}),
        ...(raw.unique !== undefined ? { unique: raw.unique } : {}),
      });
    }
    default:
      return fail(`unknown FieldType: ${raw.kind}`);
  }
}

function parseDisplay(raw: unknown): ParseResult<FieldDisplay> {
  if (
    !isRecord(raw) ||
    !isNullableStr(raw.short_label) ||
    !isNullableStr(raw.group) ||
    !(raw.member === null || isNonNegInt(raw.member)) ||
    !isNullableStr(raw.names) ||
    !isNullableStr(raw.picture) ||
    typeof raw.technical !== "boolean" ||
    (raw.member_group !== undefined && !isNullableStr(raw.member_group)) ||
    (raw.link_schema !== undefined && !isNullableStr(raw.link_schema))
  ) {
    return fail("invalid FieldDisplay");
  }
  const { short_label, group, member, member_group, names, picture, link_schema, technical } = raw;
  return ok({
    short_label,
    group,
    member,
    ...(member_group !== undefined ? { member_group } : {}),
    names,
    picture,
    ...(link_schema !== undefined ? { link_schema } : {}),
    technical,
  });
}

function parseField(raw: unknown): ParseResult<FieldDescriptor> {
  if (!isRecord(raw) || !isNonEmpty(raw.name) || typeof raw.label !== "string") {
    return fail("invalid FieldDescriptor");
  }
  const ft = parseFieldType(raw.field_type);
  if (!ft.ok) return ft;
  const constraints = parseConstraints(raw.constraints);
  if (!constraints.ok) return constraints;
  const display = raw.display === undefined ? ok(undefined) : parseDisplay(raw.display);
  if (!display.ok) return display;
  return ok({
    name: raw.name,
    label: raw.label,
    field_type: ft.value,
    constraints: constraints.value,
    display: display.value,
  });
}

export function parseMemberCapabilities(raw: unknown): ParseResult<MemberCapabilities> {
  if (
    !isRecord(raw) ||
    typeof raw.can_add !== "boolean" ||
    typeof raw.can_remove !== "boolean" ||
    typeof raw.can_reorder !== "boolean" ||
    (raw.resize_reason !== undefined && !isNullableStr(raw.resize_reason))
  ) {
    return fail("invalid MemberCapabilities");
  }
  return ok({
    can_add: raw.can_add,
    can_remove: raw.can_remove,
    can_reorder: raw.can_reorder,
    ...(raw.resize_reason !== undefined ? { resize_reason: raw.resize_reason } : {}),
  });
}

function parseMemberSchema(raw: unknown): ParseResult<MemberSchema> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.label) ||
    !isNonEmpty(raw.item_label) ||
    !inIntRange(raw.min_count, 255) ||
    !inIntRange(raw.max_count, 255) ||
    raw.min_count > raw.max_count
  ) {
    return fail("invalid MemberSchema");
  }
  if (raw.count_field !== undefined && !isNullableStr(raw.count_field)) {
    return fail("invalid MemberSchema.count_field");
  }
  if (raw.order_field !== undefined && !isNullableStr(raw.order_field)) {
    return fail("invalid MemberSchema.order_field");
  }
  if (
    raw.new_slot_sentinel !== undefined &&
    raw.new_slot_sentinel !== null &&
    !inIntRange(raw.new_slot_sentinel, 255)
  ) {
    return fail("invalid MemberSchema.new_slot_sentinel");
  }
  if (
    raw.groups !== undefined &&
    (!Array.isArray(raw.groups) || !raw.groups.every((g) => typeof g === "string"))
  ) {
    return fail("invalid MemberSchema.groups");
  }
  if (raw.can_add !== undefined && typeof raw.can_add !== "boolean") {
    return fail("invalid MemberSchema.can_add");
  }
  if (raw.can_remove !== undefined && typeof raw.can_remove !== "boolean") {
    return fail("invalid MemberSchema.can_remove");
  }
  if (raw.can_reorder !== undefined && typeof raw.can_reorder !== "boolean") {
    return fail("invalid MemberSchema.can_reorder");
  }
  if (raw.resize_reason !== undefined && !isNullableStr(raw.resize_reason)) {
    return fail("invalid MemberSchema.resize_reason");
  }
  return ok({
    label: raw.label,
    item_label: raw.item_label,
    min_count: raw.min_count,
    max_count: raw.max_count,
    ...(raw.count_field !== undefined ? { count_field: raw.count_field } : {}),
    ...(raw.order_field !== undefined ? { order_field: raw.order_field } : {}),
    ...(raw.new_slot_sentinel !== undefined ? { new_slot_sentinel: raw.new_slot_sentinel } : {}),
    ...(raw.groups !== undefined ? { groups: raw.groups } : {}),
    ...(raw.can_add !== undefined ? { can_add: raw.can_add } : {}),
    ...(raw.can_remove !== undefined ? { can_remove: raw.can_remove } : {}),
    ...(raw.can_reorder !== undefined ? { can_reorder: raw.can_reorder } : {}),
    ...(raw.resize_reason !== undefined ? { resize_reason: raw.resize_reason } : {}),
  });
}

const isOperation = (v: unknown): v is SchemaOperation =>
  v === "read" || v === "update" || v === "create" || v === "delete";

function parseTemplate(raw: unknown): ParseResult<EntitySchema["creation_template"]> {
  if (raw === undefined || raw === null) return ok(raw);
  if (!isRecord(raw)) return fail("invalid EntitySchema.creation_template");
  const template: Record<string, FieldValue> = {};
  for (const [name, value] of Object.entries(raw)) {
    const parsed = parseWireField(value);
    if (!parsed.ok) return parsed;
    template[name] = parsed.value;
  }
  return ok(template);
}

function parseSchema(raw: unknown): ParseResult<EntitySchema> {
  if (!isRecord(raw) || !isNonEmpty(raw.id) || typeof raw.label !== "string") {
    return fail("invalid EntitySchema");
  }
  const fields = parseArray(raw.fields, "EntitySchema.fields", parseField);
  if (!fields.ok) return fields;
  const operations =
    raw.operations === undefined
      ? ok(undefined)
      : parseArray(raw.operations, "EntitySchema.operations", (op) =>
          isOperation(op) ? ok(op) : fail("unknown EntitySchema operation"),
        );
  if (!operations.ok) return operations;
  const template = parseTemplate(raw.creation_template);
  if (!template.ok) return template;
  const schema = {
    id: raw.id,
    label: raw.label,
    fields: fields.value,
    ...(operations.value !== undefined ? { operations: operations.value } : {}),
    ...(template.value !== undefined ? { creation_template: template.value } : {}),
  };
  if (raw.members !== undefined && raw.members !== null) {
    const members = parseMemberSchema(raw.members);
    if (!members.ok) return members;
    return ok({ ...schema, members: members.value });
  }
  return ok(schema);
}

function parseRecordRef(raw: unknown): ParseResult<RecordRef> {
  if (!isRecord(raw) || typeof raw.schema_id !== "string" || typeof raw.id !== "string") {
    return fail("invalid RecordRef");
  }
  return ok({ schema_id: raw.schema_id, id: raw.id });
}

function parseEnableAction(raw: unknown): ParseResult<EnableStorageAction> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.label) ||
    typeof raw.impact !== "string" ||
    !isNonEmpty(raw.field)
  ) {
    return fail("invalid EnableStorageAction");
  }
  const value = parseWireField(raw.value);
  if (!value.ok) return value;
  return ok({ label: raw.label, impact: raw.impact, field: raw.field, value: value.value });
}

export function parseFieldAvailability(raw: unknown): ParseResult<FieldAvailability> {
  if (!isRecord(raw) || typeof raw.state !== "string") return fail("invalid FieldAvailability");
  if (raw.state === "stored") return ok({ state: "stored" });
  if (raw.state === "not_stored") {
    return typeof raw.reason === "string"
      ? ok({ state: "not_stored", reason: raw.reason })
      : fail("invalid FieldAvailability");
  }
  if (raw.state === "can_be_stored") {
    if (typeof raw.reason !== "string") return fail("invalid FieldAvailability");
    if (raw.enable_action === undefined || raw.enable_action === null) {
      return ok({
        state: "can_be_stored",
        reason: raw.reason,
        ...(raw.enable_action === null ? { enable_action: null } : {}),
      });
    }
    const action = parseEnableAction(raw.enable_action);
    if (!action.ok) return action;
    return ok({ state: "can_be_stored", reason: raw.reason, enable_action: action.value });
  }
  return fail("invalid FieldAvailability");
}

function parseDerivedListItem(raw: unknown): ParseResult<DerivedListItem> {
  if (!isRecord(raw) || typeof raw.text !== "string") return fail("invalid DerivedListItem");
  if (raw.detail !== undefined && !isNullableStr(raw.detail))
    return fail("invalid DerivedListItem");
  let target: RecordRef | null | undefined;
  if (raw.target !== undefined) {
    if (raw.target === null) target = null;
    else {
      const ref = parseRecordRef(raw.target);
      if (!ref.ok) return ref;
      target = ref.value;
    }
  }
  return ok({
    text: raw.text,
    ...(raw.detail !== undefined ? { detail: raw.detail } : {}),
    ...(target !== undefined ? { target } : {}),
  });
}

function parseValueOrigin(raw: unknown): ParseResult<ValueOrigin> {
  if (!isRecord(raw) || typeof raw.kind !== "string" || typeof raw.label !== "string") {
    return fail("invalid ValueOrigin");
  }
  if (raw.kind === "field" && isNonEmpty(raw.field)) {
    return ok({ kind: "field", field: raw.field, label: raw.label });
  }
  if (raw.kind === "record") {
    const rec = parseRecordRef(raw.record);
    return rec.ok ? ok({ kind: "record", record: rec.value, label: raw.label }) : rec;
  }
  return fail("invalid ValueOrigin");
}

export function parseDerivedValue(raw: unknown): ParseResult<DerivedValue> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.id) ||
    typeof raw.label !== "string" ||
    typeof raw.value !== "string" ||
    typeof raw.reason !== "string"
  ) {
    return fail("invalid DerivedValue");
  }
  if (raw.member !== undefined && raw.member !== null && !isNonNegInt(raw.member)) {
    return fail("invalid DerivedValue.member");
  }
  if (raw.group !== undefined && !isNullableStr(raw.group)) {
    return fail("invalid DerivedValue.group");
  }
  const items =
    raw.items === undefined
      ? ok(undefined)
      : parseArray(raw.items, "derived.items", parseDerivedListItem);
  if (!items.ok) return items;
  const decidedBy =
    raw.decided_by === undefined
      ? ok(undefined)
      : parseArray(raw.decided_by, "derived.decided_by", parseValueOrigin);
  if (!decidedBy.ok) return decidedBy;
  return ok({
    id: raw.id,
    label: raw.label,
    value: raw.value,
    reason: raw.reason,
    ...(raw.member !== undefined ? { member: raw.member } : {}),
    ...(raw.group !== undefined ? { group: raw.group } : {}),
    ...(items.value !== undefined ? { items: items.value } : {}),
    ...(decidedBy.value !== undefined ? { decided_by: decidedBy.value } : {}),
  });
}

export function parseEntitySchemasResponse(raw: unknown): ParseResult<EntitySchemasResponse> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.project_id) ||
    !isNonNegInt(raw.rev) ||
    !isNonEmpty(raw.profile_id)
  ) {
    return fail("invalid EntitySchemasResponse");
  }
  const schemas = parseArray(raw.schemas, "schemas", parseSchema);
  if (!schemas.ok) return schemas;
  return ok({
    project_id: raw.project_id,
    rev: raw.rev,
    profile_id: raw.profile_id,
    schemas: schemas.value,
  });
}

function parseEntitySummary(raw: unknown): ParseResult<EntitySummary> {
  if (!isRecord(raw) || !isNonEmpty(raw.id) || typeof raw.label !== "string") {
    return fail("invalid EntitySummary");
  }
  return ok({ id: raw.id, label: raw.label });
}

export function parseEntitySearchResponse(raw: unknown): ParseResult<EntitySearchResponse> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.project_id) ||
    !isNonNegInt(raw.rev) ||
    !isNonEmpty(raw.schema_id) ||
    !isNonNegInt(raw.total) ||
    !isNonNegInt(raw.offset) ||
    !isNonNegInt(raw.limit) ||
    typeof raw.truncated !== "boolean"
  ) {
    return fail("invalid EntitySearchResponse");
  }
  const nextOffset = raw.next_offset === null ? null : raw.next_offset;
  if (nextOffset !== null && !isNonNegInt(nextOffset)) {
    return fail("invalid EntitySearchResponse.next_offset");
  }
  const items = parseArray(raw.items, "items", parseEntitySummary);
  if (!items.ok) return items;
  return ok({
    project_id: raw.project_id,
    rev: raw.rev,
    schema_id: raw.schema_id,
    items: items.value,
    total: raw.total,
    offset: raw.offset,
    limit: raw.limit,
    truncated: raw.truncated,
    next_offset: nextOffset,
  });
}

function parseProposal(item: unknown): ParseResult<ProposalSummary> {
  if (
    !isRecord(item) ||
    !isNonEmpty(item.id) ||
    !isNonEmpty(item.project_id) ||
    !isNonEmpty(item.request_id) ||
    !isNonNegInt(item.expected_revision) ||
    typeof item.patch_json !== "string" ||
    !isNonEmpty(item.status) ||
    !isNullableStr(item.reject_reason) ||
    !isSafeInt(item.expires_at) ||
    !isSafeInt(item.created_at)
  ) {
    return fail("invalid ProposalSummary");
  }
  return ok({
    id: item.id,
    project_id: item.project_id,
    request_id: item.request_id,
    expected_revision: item.expected_revision,
    patch_json: item.patch_json,
    status: item.status,
    reject_reason: item.reject_reason,
    expires_at: item.expires_at,
    created_at: item.created_at,
  });
}

export const parseProposalList = (raw: unknown): ParseResult<readonly ProposalSummary[]> =>
  parseArray(raw, "proposals", parseProposal);

function parsePlannedOperation(raw: unknown): ParseResult<PlannedOperation> {
  if (
    !isRecord(raw) ||
    typeof raw.resource_ref !== "string" ||
    typeof raw.kind !== "string" ||
    typeof raw.schema_id !== "string" ||
    typeof raw.resolved_op !== "string" ||
    typeof raw.resolved_id !== "string" ||
    !isNonNegInt(raw.patch_count) ||
    !isNonNegInt(raw.bytes_changed)
  )
    return fail("invalid PlannedOperation");
  const { resource_ref, kind, schema_id, resolved_op, resolved_id, patch_count, bytes_changed } =
    raw;
  return ok({
    ...{ resource_ref, kind, schema_id, resolved_op, resolved_id },
    ...{ patch_count, bytes_changed },
  });
}

export function parseAuthoringReconcileResponse(
  raw: unknown,
): ParseResult<AuthoringReconcileResponse> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.project_id) ||
    !isNonNegInt(raw.rev) ||
    (raw.mode !== "dry_run" && raw.mode !== "propose") ||
    typeof raw.ok !== "boolean" ||
    !isNonNegInt(raw.patch_count) ||
    !isNonNegInt(raw.bytes_changed)
  )
    return fail("invalid AuthoringReconcileResponse");
  const order = parseArray(raw.resolved_order, "resolved_order", (ref) =>
    typeof ref === "string" ? ok(ref) : fail("invalid resolved_order"),
  );
  if (!order.ok) return order;
  const refs = parseTexts(raw.resolved_refs, "resolved_refs");
  if (!refs.ok) return refs;
  const planned = parseArray(raw.planned_operations, "planned", parsePlannedOperation);
  if (!planned.ok) return planned;
  const diagnostics = parseArray(raw.diagnostics, "diagnostics", parseDiagnostic);
  if (!diagnostics.ok) return diagnostics;
  const proposal = raw.proposal == null ? ok(undefined) : parseProposal(raw.proposal);
  if (!proposal.ok) return proposal;
  return ok({
    project_id: raw.project_id,
    rev: raw.rev,
    mode: raw.mode,
    ok: raw.ok,
    resolved_order: order.value,
    resolved_refs: refs.value,
    planned_operations: planned.value,
    patch_count: raw.patch_count,
    bytes_changed: raw.bytes_changed,
    diagnostics: diagnostics.value,
    ...(proposal.value !== undefined ? { proposal: proposal.value } : {}),
  });
}

export function parseCommandMetaList(raw: unknown): ParseResult<readonly CommandMeta[]> {
  return parseArray(raw, "commands", (item) => {
    if (
      !isRecord(item) ||
      !isNonEmpty(item.name) ||
      typeof item.description !== "string" ||
      !isRisk(item.risk) ||
      !Array.isArray(item.required_capabilities) ||
      !item.required_capabilities.every((c) => typeof c === "string")
    ) {
      return fail("invalid CommandMeta");
    }
    return ok({
      name: item.name,
      description: item.description,
      risk: item.risk,
      required_capabilities: item.required_capabilities,
      input_schema: item.input_schema ?? null,
    });
  });
}

export function parseCheckpointRecord(raw: unknown): ParseResult<CheckpointRecord> {
  if (!isRecord(raw)) return fail("invalid CheckpointRecord");
  const { id, project_id, rev, label, kind, summary, blob_sha256, created_at } = raw;
  if (!isNonEmpty(id) || !isNonEmpty(project_id) || !isNonNegInt(rev) || !isNonEmpty(label)) {
    return fail("invalid CheckpointRecord");
  }
  if (
    !isCheckpointKind(kind) ||
    typeof summary !== "string" ||
    !isNonEmpty(blob_sha256) ||
    !isSafeInt(created_at)
  ) {
    return fail("invalid CheckpointRecord");
  }
  return ok({ id, project_id, rev, label, kind, summary, blob_sha256, created_at });
}

function parseVersionName(raw: unknown): ParseResult<VersionName> {
  if (
    !isRecord(raw) ||
    !isNonNegInt(raw.rev) ||
    !isNonEmpty(raw.name) ||
    typeof raw.name_by_agent !== "boolean"
  ) {
    return fail("invalid version");
  }
  return ok({ rev: raw.rev, name: raw.name, byAgent: raw.name_by_agent });
}

export const parseVersionNames = (raw: unknown): ParseResult<readonly VersionName[]> =>
  parseArray(raw, "versions", parseVersionName);

export function parseCheckpointListResponse(raw: unknown): ParseResult<CheckpointListResponse> {
  if (!isRecord(raw)) return fail("invalid CheckpointListResponse");
  const { project_id, total, offset, limit, truncated, next_offset } = raw;
  if (!isNonEmpty(project_id) || !isNonNegInt(total) || !isNonNegInt(offset) || !isNonNegInt(limit))
    return fail("invalid CheckpointListResponse");
  if (typeof truncated !== "boolean" || (next_offset !== null && !isNonNegInt(next_offset)))
    return fail("invalid CheckpointListResponse");
  const items = parseArray(raw.items, "items", parseCheckpointRecord);
  return items.ok
    ? ok({ project_id, items: items.value, total, offset, limit, truncated, next_offset })
    : items;
}

const PROVIDER_KINDS: ReadonlySet<string> = new Set<ProviderKind>([
  "anthropic",
  "open_ai",
  "gemini",
  "open_ai_compatible",
]);
const isProviderKind = (v: unknown): v is ProviderKind =>
  typeof v === "string" && PROVIDER_KINDS.has(v);

export function parseCheckpointPinnedEvent(raw: unknown): ParseResult<CheckpointPinnedEvent> {
  const ev = parseStudioEvent(raw);
  if (!ev.ok) return ev;
  if (ev.value.kind !== "checkpoint.pinned") return fail("expected checkpoint.pinned event");
  const payload = parseCheckpointRecord(ev.value.payload);
  if (!payload.ok) return payload;
  return ok({ ...ev.value, kind: "checkpoint.pinned", payload: payload.value });
}

export function parseAgentStatus(raw: unknown): ParseResult<AgentStatus> {
  if (!isRecord(raw) || typeof raw.configured !== "boolean" || typeof raw.has_key !== "boolean") {
    return fail("invalid AgentStatus");
  }
  const provider = raw.provider ?? null;
  const model = raw.model ?? null;
  const base_url = raw.base_url ?? null;
  if (provider !== null && !isProviderKind(provider)) return fail("invalid AgentStatus.provider");
  if (!isNullableStr(model) || !isNullableStr(base_url)) return fail("invalid AgentStatus fields");
  const cli = raw.cli ?? null;
  if (cli !== null && !isCliKind(cli)) return fail("invalid AgentStatus.cli");
  const effort = raw.effort ?? null;
  if (effort !== null && !isEffort(effort)) return fail("invalid AgentStatus.effort");
  const { configured, has_key } = raw;
  return ok({ configured, provider, model, base_url, has_key, cli, effort });
}

const EFFORTS: ReadonlySet<unknown> = new Set<Effort>([
  "none",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
]);
const isEffort = (v: unknown): v is Effort => EFFORTS.has(v);

const isCliKind = (v: unknown): v is CliKind => v === "claude_code" || v === "codex";

function parseCliState(raw: unknown): ParseResult<CliState> {
  if (!isRecord(raw)) return fail("invalid agent state");
  const { status, billing, reason } = raw;
  if (status === "signed_out" || status === "not_found" || status === "helper_missing") {
    return ok({ status });
  }
  if (status === "unusable" && isNonEmpty(reason)) return ok({ status, reason });
  const signInEnds = raw.sign_in_ends ?? null;
  if (status !== "ready" || !isNullableStr(signInEnds)) return fail("invalid agent state");
  if (billing === "sign_in" || billing === "api_key") return ok({ status, billing, signInEnds });
  return isRecord(billing) && typeof billing.other === "string"
    ? ok({ status, billing: "other", signInEnds })
    : fail("invalid agent billing");
}

function parseCliModel(raw: unknown): ParseResult<CliModel> {
  if (!isRecord(raw)) return fail("invalid agent model");
  const { id, name, is_default: isDefault, default_effort: defaultEffort } = raw;
  if (!isNonEmpty(id) || !isNonEmpty(name) || typeof isDefault !== "boolean")
    return fail("invalid agent model");
  if (defaultEffort !== null && !isEffort(defaultEffort)) return fail("invalid default effort");
  const efforts = parseArray(raw.efforts, "efforts", (level) =>
    isEffort(level) ? ok(level) : fail("invalid effort"),
  );
  return efforts.ok ? ok({ id, name, isDefault, efforts: efforts.value, defaultEffort }) : efforts;
}

export function parseCliAgent(raw: unknown): ParseResult<CliAgent> {
  if (!isRecord(raw) || !isCliKind(raw.kind)) return fail("invalid agent");
  const state = parseCliState(raw.state);
  if (!state.ok) return state;
  const models = parseArray(raw.models, "models", parseCliModel);
  return models.ok ? ok({ kind: raw.kind, state: state.value, models: models.value }) : models;
}

/** An API provider's models. They have no effort levels. */
export function parseModelList(raw: unknown): ParseResult<ModelList> {
  if (!isRecord(raw) || typeof raw.partial !== "boolean") return fail("invalid model list");
  const models = parseArray(raw.models, "models", parseCliModel);
  return models.ok ? ok({ models: models.value, partial: raw.partial }) : models;
}

/** Null means the file picker was cancelled. */
export function parsePickedAgent(raw: unknown): ParseResult<CliAgent | null> {
  return raw === null ? ok(null) : parseCliAgent(raw);
}

const isNullableCount = (v: unknown): v is number | null => v === null || isNonNegInt(v);

function parsePlanLimit(raw: unknown): ParseResult<PlanLimit> {
  if (!isRecord(raw)) return fail("invalid plan limit");
  const { minutes, model, used_percent: usedPercent, resets_at: resetsAt } = raw;
  return isNullableCount(minutes) &&
    (model === null || isNonEmpty(model)) &&
    isNonNegInt(usedPercent) &&
    isNullableCount(resetsAt)
    ? ok({ minutes, model, usedPercent, resetsAt })
    : fail("invalid plan limit");
}

export function parsePlanUsage(raw: unknown): ParseResult<PlanUsage> {
  if (!isRecord(raw)) return fail("invalid plan usage");
  const { status } = raw;
  if (status === "no_plan_limit" || status === "not_available") return ok({ status });
  if (status !== "limits") return fail("invalid plan usage");
  const limits = parseArray(raw.limits, "plan limits", parsePlanLimit);
  return limits.ok ? ok({ status, limits: limits.value }) : limits;
}

function parseChatUsage(raw: unknown): ParseResult<ChatUsage> {
  if (!isRecord(raw)) return fail("invalid chat usage");
  const limits = parseArray(raw.limits, "plan limits", parsePlanLimit);
  if (!limits.ok) return limits;
  const { tokens } = raw;
  if (tokens === null) return ok({ limits: limits.value, tokens });
  return isRecord(tokens) && isNonNegInt(tokens.used) && isNullableCount(tokens.window)
    ? ok({ limits: limits.value, tokens: { used: tokens.used, window: tokens.window } })
    : fail("invalid chat tokens");
}

export function parseAgentTestResult(raw: unknown): ParseResult<AgentTestResult> {
  if (
    !isRecord(raw) ||
    typeof raw.ok !== "boolean" ||
    !isProviderKind(raw.provider) ||
    typeof raw.model !== "string"
  ) {
    return fail("invalid AgentTestResult");
  }
  return ok({ ok: raw.ok, provider: raw.provider, model: raw.model });
}

export function parseLocalModels(raw: unknown): ParseResult<readonly LocalModel[]> {
  return parseArray(raw, "local models", (item) =>
    isRecord(item) && isNonEmpty(item.server) && isNonEmpty(item.base_url) && isNonEmpty(item.model)
      ? ok({ server: item.server, baseUrl: item.base_url, model: item.model })
      : fail("invalid LocalModel"),
  );
}

export function parseAgentTurnReply(raw: unknown): ParseResult<AgentTurnReply> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.turn_id) ||
    typeof raw.content !== "string" ||
    !isNonNegInt(raw.tool_calls)
  ) {
    return fail("invalid AgentTurnReply");
  }
  const reply = { turn_id: raw.turn_id, content: raw.content, tool_calls: raw.tool_calls };
  const usage = parseChatUsage(raw.usage);
  return ok(usage.ok ? { ...reply, usage: usage.value } : reply);
}
