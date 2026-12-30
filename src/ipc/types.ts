export type ParseResult<T> = { ok: true; value: T } | { ok: false; error: string };

export const STUDIO_EVENT_CHANNEL = "studio-event";

export type KnownStudioEventKind =
  | "agent.focus"
  | "ui.navigate"
  | "proposal.created"
  | "proposal.rejected"
  | "revision.committed"
  | "project.opened"
  | "checkpoint.pinned"
  | "emu.input"
  | "emu.takeover";

export type StudioEventKind = KnownStudioEventKind | (string & {});

export interface StudioEvent {
  readonly seq: number;
  readonly project_id: string;
  readonly kind: StudioEventKind;
  readonly payload: unknown;
  readonly timestamp_ms: number;
}

export interface ErrorPayload {
  readonly code: string;
  readonly message: string;
  /** Only on a refused `authoring_reconcile`. */
  readonly diagnostics?: readonly AuthoringDiagnostic[];
}

export interface AuthoringDiagnostic {
  readonly code: string;
  readonly severity: "error" | "warning" | "info";
  readonly resource_ref: string | null;
  /** `/resources/N/fields/<name>` or `/fields/<name>` when it is about one value. */
  readonly field_path: string | null;
  readonly message: string;
  readonly constraints: Readonly<Record<string, string>>;
  readonly suggested_fix: string | null;
}

export type RiskLevel = "read_only" | "stage_proposal" | "commit_mutation" | "control";

export interface CommandMeta {
  readonly name: string;
  readonly description: string;
  readonly risk: RiskLevel;
  readonly required_capabilities: readonly string[];
  readonly input_schema: unknown;
}

export type CapabilityKind =
  | "hex_inspect"
  | "byte_diff"
  | "entity_read"
  | "entity_edit"
  | "entity_create"
  | "entity_delete"
  | "script_edit"
  | "asset_import"
  | "map_view"
  | "map_author"
  | "patch_export"
  | "playtest"
  | "source_build";

export interface CapabilityDescriptor {
  readonly kind: CapabilityKind;
  readonly available: boolean;
  readonly reason: string | null;
}

export interface McpConnection {
  readonly url: string;
  readonly manifestPath: string;
  readonly shimPath: string | null;
}

/** `outdated` points at another copy of Cartridge. */
export type AgentRegistration = "none" | "current" | "outdated" | "disabled" | "unreadable";

/** Agents Cartridge can add itself to. */
export type ConnectableAgentId = "claude" | "codex" | "agy";

export interface OutsideAgent {
  readonly id: ConnectableAgentId;
  readonly installed: boolean;
  readonly registration: AgentRegistration;
}

export interface ProjectSummary {
  readonly id: string;
  readonly title: string;
  readonly base_blob_sha256: string;
  readonly head_rev: number;
  readonly created_at: number;
}

export interface LayerSummary {
  readonly layer: number;
  readonly profile_id: string | null;
  readonly profile_title: string | null;
  readonly downgrade_reason: string | null;
}

export interface ProjectListItem extends ProjectSummary, LayerSummary {
  readonly header: RomHeader | null;
}

export interface RomLibraryEntry extends LayerSummary {
  readonly base_blob_sha256: string;
  readonly project_count: number;
  readonly latest_created_at: number;
  readonly header: RomHeader | null;
}

export interface RomProbeResult extends LayerSummary {
  readonly header: RomHeader;
  readonly capabilities: readonly CapabilityDescriptor[];
}

export interface WorkspacePoint {
  readonly n: number;
  readonly map_id: string;
  readonly x: number;
  readonly y: number;
  readonly to?: readonly [number, number] | null;
  readonly entity?: { readonly schema_id: string; readonly entity_id: string } | null;
}

export interface WorkspaceMap {
  readonly map_id: string;
  readonly name: string;
  readonly picked: { readonly schema_id: string; readonly entity_id: string } | null;
  readonly points: readonly WorkspacePoint[];
}

export interface WorkspaceSyncInput {
  readonly active_project_id: string | null;
  readonly active_pane: string | null;
  readonly selected_entity: { readonly schema_id: string; readonly entity_id: string } | null;
  readonly map?: WorkspaceMap | null;
  readonly emulator_status: string | null;
  readonly human_takeover: boolean;
}

export interface RomHeader {
  readonly platform_id: string;
  readonly title: string;
  readonly game_code: string;
  readonly maker_code: string;
  readonly version: number;
  readonly header_checksum_valid: boolean;
  readonly rom_size: number;
  readonly sha256: string;
}

export interface ProjectSnapshot {
  readonly project: ProjectSummary;
  readonly header: RomHeader;
  readonly head_blob_sha256: string;
  readonly capabilities: readonly CapabilityDescriptor[];
}

export interface ExportedPatch {
  readonly project_id: string;
  readonly target_rev: number;
  readonly target_sha256: string;
  readonly path: string;
  readonly size: number;
}

export type NumberKind = "u8" | "u16" | "u32" | "i8" | "i16" | "i32";
export type IntStorage = "u8" | "u16" | "u32";

export interface RecordRef {
  readonly schema_id: string;
  readonly id: string;
}

export interface FieldLimit {
  readonly min: number | null;
  readonly max: number | null;
  readonly reason: string | null;
}

export interface ScaledIntSpec {
  readonly storage: IntStorage;
  readonly raw_max: number;
  readonly display_max: number;
}

export interface BitFlagSpec {
  readonly bit: number;
  readonly label: string;
  readonly description?: string | null;
}

export interface ScaledIntValue {
  readonly display?: number | null;
  readonly raw?: number | null;
}

export type FieldValue =
  | { readonly kind: NumberKind | "pointer"; readonly value: number }
  | { readonly kind: "bool"; readonly value: boolean }
  | { readonly kind: "text" | "enum" | "entity_ref"; readonly value: string }
  | { readonly kind: "bytes"; readonly value: readonly number[] }
  | { readonly kind: "scaled_int"; readonly value: ScaledIntValue }
  | { readonly kind: "bitset"; readonly value: number }
  | { readonly kind: "list"; readonly value: readonly FieldValue[] };

export interface FieldConstraints {
  readonly min: number | null;
  readonly max: number | null;
  readonly readonly: boolean;
}

export interface ListFieldSpec {
  readonly item_type: FieldType;
  readonly item_constraints: FieldConstraints;
  readonly min_len: number;
  readonly max_len: number;
  readonly empty_value?: FieldValue | null;
  readonly gapless?: boolean;
  readonly unique?: boolean;
}

export type FieldType =
  | { readonly kind: NumberKind }
  | { readonly kind: "bool" }
  | { readonly kind: "text"; readonly max_len: number }
  | { readonly kind: "pointer" }
  | { readonly kind: "enum"; readonly variants: readonly string[] }
  | { readonly kind: "bytes"; readonly len: number }
  | { readonly kind: "entity_ref"; readonly target_schema: string }
  | ({ readonly kind: "scaled_int" } & ScaledIntSpec)
  | {
      readonly kind: "bitset";
      readonly bits: readonly BitFlagSpec[];
      readonly min_selected?: number | null;
      readonly max_selected?: number | null;
    }
  | ({ readonly kind: "list" } & ListFieldSpec);

/** How a value is shown. Ids and groups come from the game's profile. */
export interface FieldDisplay {
  readonly short_label: string | null;
  readonly group: string | null;
  readonly member: number | null;
  readonly member_group?: string | null;
  readonly names: string | null;
  readonly picture: string | null;
  readonly link_schema?: string | null;
  readonly technical: boolean;
}

export interface FieldDescriptor {
  readonly name: string;
  readonly label: string;
  readonly field_type: FieldType;
  readonly constraints: FieldConstraints;
  readonly display?: FieldDisplay;
}

export interface MemberCapabilities {
  readonly can_add: boolean;
  readonly can_remove: boolean;
  readonly can_reorder: boolean;
  readonly resize_reason?: string | null;
}

export interface MemberSchema {
  readonly label: string;
  readonly item_label: string;
  readonly min_count: number;
  readonly max_count: number;
  readonly count_field?: string | null;
  readonly order_field?: string | null;
  readonly new_slot_sentinel?: number | null;
  readonly groups?: readonly string[];
  readonly can_add?: boolean;
  readonly can_remove?: boolean;
  readonly can_reorder?: boolean;
  readonly resize_reason?: string | null;
}

export type SchemaOperation = "read" | "update" | "create" | "delete";

export interface EntitySchema {
  readonly id: string;
  readonly label: string;
  readonly fields: readonly FieldDescriptor[];
  /** Missing from an older runtime, which can't create or delete. */
  readonly operations?: readonly SchemaOperation[];
  readonly creation_template?: Readonly<Record<string, FieldValue>> | null;
  readonly members?: MemberSchema | null;
}

export interface EnableStorageAction {
  readonly label: string;
  readonly impact: string;
  readonly field: string;
  readonly value: FieldValue;
}

export type FieldAvailability =
  | { readonly state: "stored" }
  | {
      readonly state: "can_be_stored";
      readonly reason: string;
      readonly enable_action?: EnableStorageAction | null;
    }
  | {
      readonly state: "not_stored";
      readonly reason: string;
    };

export interface DerivedListItem {
  readonly text: string;
  readonly detail?: string | null;
  readonly target?: RecordRef | null;
}

export type ValueOrigin =
  | { readonly kind: "field"; readonly field: string; readonly label: string }
  | { readonly kind: "record"; readonly record: RecordRef; readonly label: string };

export interface DerivedValue {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly items?: readonly DerivedListItem[];
  readonly member?: number | null;
  readonly group?: string | null;
  readonly reason: string;
  readonly decided_by?: readonly ValueOrigin[];
}

export interface EntitySchemasResponse {
  readonly project_id: string;
  readonly rev: number;
  readonly profile_id: string;
  readonly schemas: readonly EntitySchema[];
}

export interface EntitySummary {
  readonly id: string;
  readonly label: string;
}

export interface EntitySearchResponse {
  readonly project_id: string;
  readonly rev: number;
  readonly schema_id: string;
  readonly items: readonly EntitySummary[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  readonly truncated: boolean;
  readonly next_offset: number | null;
}

export interface ProposalSummary {
  readonly id: string;
  readonly project_id: string;
  readonly request_id: string;
  readonly expected_revision: number;
  readonly patch_json: string;
  readonly status: string;
  readonly reject_reason: string | null;
  readonly expires_at: number;
  readonly created_at: number;
}

export type ReconcileMode = "dry_run" | "propose";

/** One record in a bundle. The runtime refuses any other key. */
export interface EntityResource {
  readonly kind: "entity";
  readonly ref: string;
  readonly op: "create" | "update" | "delete";
  readonly schema_id: string;
  readonly id?: string;
  readonly fields?: Readonly<Record<string, FieldValue>>;
}

export interface PlannedOperation {
  readonly resource_ref: string;
  readonly kind: string;
  readonly schema_id: string;
  readonly resolved_op: string;
  readonly resolved_id: string;
  readonly patch_count: number;
  readonly bytes_changed: number;
}

export interface AuthoringReconcileResponse {
  readonly project_id: string;
  readonly rev: number;
  readonly mode: ReconcileMode;
  readonly ok: boolean;
  readonly resolved_order: readonly string[];
  readonly resolved_refs: Readonly<Record<string, string>>;
  readonly planned_operations: readonly PlannedOperation[];
  readonly patch_count: number;
  readonly bytes_changed: number;
  readonly diagnostics: readonly AuthoringDiagnostic[];
  readonly proposal?: ProposalSummary;
}

export type CheckpointKind = "manual" | "auto";

export interface CheckpointRecord {
  readonly id: string;
  readonly project_id: string;
  readonly rev: number;
  readonly label: string;
  readonly kind: CheckpointKind;
  readonly summary: string;
  readonly blob_sha256: string;
  readonly created_at: number;
}

/** What a saved version is called, as the runtime decides it. */
export interface VersionName {
  readonly rev: number;
  readonly name: string;
  /** An agent's own sentence, which Cartridge can't check. */
  readonly byAgent: boolean;
}

export type CheckpointPinnedEvent = StudioEvent & {
  readonly kind: "checkpoint.pinned";
  readonly payload: CheckpointRecord;
};

export interface CheckpointListResponse {
  readonly project_id: string;
  readonly items: readonly CheckpointRecord[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  readonly truncated: boolean;
  readonly next_offset: number | null;
}

export type ProviderKind = "anthropic" | "open_ai" | "gemini" | "open_ai_compatible";

export interface ModelList {
  readonly models: readonly CliModel[];
  /** The provider has more than were read. */
  readonly partial: boolean;
}

export interface AgentConfigureInput {
  readonly provider: ProviderKind;
  readonly model: string;
  readonly base_url?: string | null;
  readonly api_key?: string | null;
}

/** The agent programs a chat may use. */
export type CliKind = "claude_code" | "codex";

export type CliState =
  | {
      readonly status: "ready";
      /** `other` is another cloud or gateway, which is not a sign-in. */
      readonly billing: "sign_in" | "api_key" | "other";
      readonly signInEnds: string | null;
    }
  | { readonly status: "signed_out" | "not_found" | "helper_missing" }
  | { readonly status: "unusable"; readonly reason: string };

/** How hard a model thinks, from least to most. */
export type Effort = "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max";

export interface CliModel {
  readonly id: string;
  readonly name: string;
  readonly isDefault: boolean;
  /** Empty offers no choice. */
  readonly efforts: readonly Effort[];
  /** Null when the agent doesn't name one. */
  readonly defaultEffort: Effort | null;
}

export interface CliAgent {
  readonly kind: CliKind;
  readonly state: CliState;
  /** Empty still leaves the agent's default model. */
  readonly models: readonly CliModel[];
}

/** One limit of a plan, which starts over when its time is up. */
export interface PlanLimit {
  /** How long it runs. Null when the agent doesn't say. */
  readonly minutes: number | null;
  /** Set when only this model counts towards it, so never show it as the whole plan's. */
  readonly model: string | null;
  /** Can go over 100. */
  readonly usedPercent: number;
  /** Seconds since 1970. Null when the agent doesn't say. */
  readonly resetsAt: number | null;
}

/** `no_plan_limit` is an API key or another service. */
export type PlanUsage =
  | { readonly status: "limits"; readonly limits: readonly PlanLimit[] }
  | { readonly status: "no_plan_limit" | "not_available" };

/** What a reply says about usage. Never saved. */
export interface ChatUsage {
  /** Only what arrived during this message, often nothing. Any other limit read before still holds. */
  readonly limits: readonly PlanLimit[];
  /** How full the chat is. A null window means that its size isn't known. */
  readonly tokens: { readonly used: number; readonly window: number | null } | null;
}

export interface AgentStatus {
  readonly configured: boolean;
  readonly provider: ProviderKind | null;
  readonly model: string | null;
  readonly base_url: string | null;
  readonly has_key: boolean;
  /** The agent program the chat uses, instead of a provider. */
  readonly cli: CliKind | null;
  /** Null means the agent's own default. */
  readonly effort: Effort | null;
}

/** A model served by an app on this computer. */
export interface LocalModel {
  readonly server: string;
  readonly baseUrl: string;
  readonly model: string;
}

export interface AgentTestResult {
  readonly ok: boolean;
  readonly provider: ProviderKind;
  readonly model: string;
}

export interface AgentSendInput {
  readonly project_id: string;
  readonly prompt: string;
}

export interface AgentTurnReply {
  readonly turn_id: string;
  readonly content: string;
  readonly tool_calls: number;
  /** Absent when it can't be read, which never loses the reply. */
  readonly usage?: ChatUsage;
}
