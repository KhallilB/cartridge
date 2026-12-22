import type {
  AgentStatus,
  AgentTestResult,
  AgentTurnReply,
  CapabilityDescriptor,
  CapabilityKind,
  CheckpointKind,
  CheckpointListResponse,
  CheckpointPinnedEvent,
  CheckpointRecord,
  CliAgentCheck,
  CliHealthStatus,
  CommandMeta,
  EntitySchema,
  EntitySchemasResponse,
  EntitySearchResponse,
  EntitySummary,
  ErrorPayload,
  ExportedPatch,
  FieldDescriptor,
  FieldType,
  LayerSummary,
  LocalModelOption,
  McpClientStatus,
  McpConnection,
  ParseResult,
  ProjectListItem,
  ProjectSnapshot,
  ProjectSummary,
  ProposalSummary,
  ProviderKind,
  RiskLevel,
  RomHeader,
  RomLibraryEntry,
  RomProbeResult,
  StudioEvent,
} from "./types";

export * from "./types";

const CAPABILITY_KINDS: ReadonlySet<string> = new Set<CapabilityKind>([
  "hex_inspect",
  "byte_diff",
  "entity_read",
  "entity_edit",
  "map_view",
  "patch_export",
  "playtest",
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

export function parseErrorPayload(raw: unknown): ErrorPayload {
  if (isRecord(raw) && isNonEmpty(raw.code) && typeof raw.message === "string") {
    return { code: raw.code, message: raw.message };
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

const CLI_HEALTH_STATUSES: ReadonlySet<string> = new Set<CliHealthStatus>([
  "ready",
  "needs_mcp",
  "not_installed",
  "permission_denied",
  "not_executable",
]);
const isCliHealthStatus = (v: unknown): v is CliHealthStatus =>
  typeof v === "string" && CLI_HEALTH_STATUSES.has(v);

export function parseMcpClientStatus(raw: unknown): ParseResult<McpClientStatus> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.id) ||
    !isNonEmpty(raw.label) ||
    typeof raw.config_path !== "string" ||
    typeof raw.detected !== "boolean" ||
    typeof raw.registered !== "boolean" ||
    typeof raw.shim_ready !== "boolean" ||
    typeof raw.entry_preview !== "string"
  ) {
    return fail("invalid McpClientStatus");
  }
  return ok({
    id: raw.id,
    label: raw.label,
    configPath: raw.config_path,
    detected: raw.detected,
    registered: raw.registered,
    shimReady: raw.shim_ready,
    entryPreview: raw.entry_preview,
  });
}

export function parseMcpClientStatusList(raw: unknown): ParseResult<readonly McpClientStatus[]> {
  return parseArray(raw, "mcp_clients", parseMcpClientStatus);
}

function parseCliAgentCheck(raw: unknown): ParseResult<CliAgentCheck> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.id) ||
    !isNonEmpty(raw.label) ||
    !isNonEmpty(raw.executable) ||
    !isNullableStr(raw.executable_path) ||
    !isNullableStr(raw.version) ||
    typeof raw.installed !== "boolean" ||
    typeof raw.can_invoke !== "boolean" ||
    (raw.mcp_registered !== null && typeof raw.mcp_registered !== "boolean") ||
    !isCliHealthStatus(raw.status) ||
    typeof raw.detail !== "string" ||
    !isNullableStr(raw.recommended_fix)
  ) {
    return fail("invalid CliAgentCheck");
  }
  return ok({
    id: raw.id,
    label: raw.label,
    executable: raw.executable,
    executablePath: raw.executable_path,
    version: raw.version,
    installed: raw.installed,
    canInvoke: raw.can_invoke,
    mcpRegistered: raw.mcp_registered,
    status: raw.status,
    detail: raw.detail,
    recommendedFix: raw.recommended_fix,
  });
}

export function parseCliAgentCheckList(raw: unknown): ParseResult<readonly CliAgentCheck[]> {
  return parseArray(raw, "cli_agents", parseCliAgentCheck);
}

function parseLocalModelOption(raw: unknown): ParseResult<LocalModelOption> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.runtime) ||
    !isNonEmpty(raw.base_url) ||
    !isNonEmpty(raw.model)
  ) {
    return fail("invalid LocalModelOption");
  }
  return ok({ runtime: raw.runtime, baseUrl: raw.base_url, model: raw.model });
}

export function parseLocalModelList(raw: unknown): ParseResult<readonly LocalModelOption[]> {
  return parseArray(raw, "local_models", parseLocalModelOption);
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

function parseFieldType(raw: unknown): ParseResult<FieldType> {
  if (!isRecord(raw) || typeof raw.kind !== "string") return fail("invalid FieldType");
  switch (raw.kind) {
    case "u8":
    case "u16":
    case "u32":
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
    default:
      return fail(`unknown FieldType: ${raw.kind}`);
  }
}

function parseField(raw: unknown): ParseResult<FieldDescriptor> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.name) ||
    typeof raw.label !== "string" ||
    !isRecord(raw.constraints) ||
    typeof raw.constraints.readonly !== "boolean"
  ) {
    return fail("invalid FieldDescriptor");
  }
  const ft = parseFieldType(raw.field_type);
  if (!ft.ok) return ft;
  const min = raw.constraints.min === null ? null : raw.constraints.min;
  const max = raw.constraints.max === null ? null : raw.constraints.max;
  if ((min !== null && !isNonNegInt(min)) || (max !== null && !isNonNegInt(max))) {
    return fail("invalid FieldConstraints");
  }
  return ok({
    name: raw.name,
    label: raw.label,
    field_type: ft.value,
    constraints: { min, max, readonly: raw.constraints.readonly },
  });
}

function parseSchema(raw: unknown): ParseResult<EntitySchema> {
  if (!isRecord(raw) || !isNonEmpty(raw.id) || typeof raw.label !== "string") {
    return fail("invalid EntitySchema");
  }
  const fields = parseArray(raw.fields, "EntitySchema.fields", parseField);
  if (!fields.ok) return fields;
  return ok({ id: raw.id, label: raw.label, fields: fields.value });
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

export function parseProposalList(raw: unknown): ParseResult<readonly ProposalSummary[]> {
  return parseArray(raw, "proposals", (item) => {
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
  return ok({ configured: raw.configured, provider, model, base_url, has_key: raw.has_key });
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

export function parseAgentTurnReply(raw: unknown): ParseResult<AgentTurnReply> {
  if (
    !isRecord(raw) ||
    !isNonEmpty(raw.turn_id) ||
    typeof raw.content !== "string" ||
    !isNonNegInt(raw.tool_calls)
  ) {
    return fail("invalid AgentTurnReply");
  }
  return ok({ turn_id: raw.turn_id, content: raw.content, tool_calls: raw.tool_calls });
}
