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
  | "map_view"
  | "patch_export"
  | "playtest";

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
export type ConnectableAgentId = "claude" | "codex";

export interface OutsideAgent {
  readonly id: ConnectableAgentId | "agy";
  readonly installed: boolean;
  /** Null for an agent that has to be connected again at each launch. */
  readonly registration: AgentRegistration | null;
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

export type NumberKind = "u8" | "u16" | "u32" | "i8" | "i16";

export type FieldType =
  | { readonly kind: NumberKind }
  | { readonly kind: "bool" }
  | { readonly kind: "text"; readonly max_len: number }
  | { readonly kind: "pointer" }
  | { readonly kind: "enum"; readonly variants: readonly string[] }
  | { readonly kind: "bytes"; readonly len: number }
  | { readonly kind: "entity_ref"; readonly target_schema: string };

export interface FieldConstraints {
  readonly min: number | null;
  readonly max: number | null;
  readonly readonly: boolean;
}

/** How a value is shown. Ids and groups come from the game's profile. */
export interface FieldDisplay {
  readonly short_label: string | null;
  readonly group: string | null;
  readonly member: number | null;
  readonly names: string | null;
  readonly picture: string | null;
  readonly technical: boolean;
}

export interface FieldDescriptor {
  readonly name: string;
  readonly label: string;
  readonly field_type: FieldType;
  readonly constraints: FieldConstraints;
  readonly display?: FieldDisplay;
}

export interface EntitySchema {
  readonly id: string;
  readonly label: string;
  readonly fields: readonly FieldDescriptor[];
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

export interface AgentConfigureInput {
  readonly provider: ProviderKind;
  readonly model: string;
  readonly base_url?: string | null;
  readonly api_key?: string | null;
}

export interface AgentStatus {
  readonly configured: boolean;
  readonly provider: ProviderKind | null;
  readonly model: string | null;
  readonly base_url: string | null;
  readonly has_key: boolean;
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
}
