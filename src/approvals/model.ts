import { type FieldValue, formatBytes, formatPointer, parseWireField } from "../inspector/model";
import type { ParseResult, ProposalSummary } from "../ipc/types";
import { formatVersionLabel } from "../ui/versionLabel";

export interface AgentFocus {
  readonly schemaId: string;
  readonly entityId: string;
  readonly summary: string;
  readonly seq: number;
  readonly timestampMs: number;
}

export type ParsedProposalPayload =
  | {
      readonly kind: "entity_fields";
      readonly schemaId: string;
      readonly entityId: string;
      readonly fields: Readonly<Record<string, FieldValue>>;
      readonly totalBytes: number;
    }
  | { readonly kind: "byte_patches"; readonly patchCount: number; readonly totalBytes: number }
  | {
      readonly kind: "replace_rom";
      readonly blobSha256: string;
      readonly sourceRev: number;
      readonly changedBytes: number;
      readonly capabilitiesLost: readonly string[];
    }
  | { readonly kind: "revert_to_revision"; readonly targetRevision: number }
  | { readonly kind: "checkpoint_pin"; readonly rev: number; readonly label: string }
  | { readonly kind: "checkpoint_rewind"; readonly checkpointId: string };

export type ProposalRejectReason = "consumed" | "expired" | "stale" | "invalid";
export type ProposalEligibility =
  | { readonly eligible: true; readonly reason: null; readonly label: string }
  | { readonly eligible: false; readonly reason: ProposalRejectReason; readonly label: string };

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isNonEmpty = (v: unknown): v is string => typeof v === "string" && v.trim().length > 0;
const isNonNegInt = (v: unknown): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0;

function countPatchBytes(raw: unknown): ParseResult<{ count: number; bytes: number }> {
  if (!Array.isArray(raw)) return { ok: false, error: "patches must be an array" };
  let bytes = 0;
  for (const item of raw) {
    if (!isObj(item) || !isNonNegInt(item.offset) || !Array.isArray(item.bytes))
      return { ok: false, error: "invalid BytePatch entry" };
    bytes += item.bytes.length;
  }
  return { ok: true, value: { count: raw.length, bytes } };
}

export function parseProposalPayload(patchJson: string): ParseResult<ParsedProposalPayload> {
  let raw: unknown;
  try {
    raw = JSON.parse(patchJson);
  } catch {
    return { ok: false, error: "invalid JSON" };
  }
  if (!isObj(raw) || typeof raw.kind !== "string")
    return { ok: false, error: "missing proposal kind" };
  if (raw.kind === "byte_patches") {
    const stats = countPatchBytes(raw.patches);
    if (!stats.ok) return stats;
    if (isNonEmpty(raw.schema_id) && isNonEmpty(raw.entity_id) && isObj(raw.fields)) {
      const fields: Record<string, FieldValue> = {};
      for (const [k, v] of Object.entries(raw.fields)) {
        const parsed = parseWireField(v);
        if (!parsed.ok) return parsed;
        fields[k] = parsed.value;
      }
      return {
        ok: true,
        value: {
          kind: "entity_fields",
          schemaId: raw.schema_id,
          entityId: raw.entity_id,
          fields,
          totalBytes: stats.value.bytes,
        },
      };
    }
    return {
      ok: true,
      value: { kind: "byte_patches", patchCount: stats.value.count, totalBytes: stats.value.bytes },
    };
  }
  if (raw.kind === "replace_rom") {
    if (!isNonEmpty(raw.blob_sha256) || !isNonNegInt(raw.source_rev))
      return { ok: false, error: "invalid replace_rom payload" };
    // Unknown impact is not "nothing lost": without both, the import cannot be approved.
    const lost = raw.capabilities_lost;
    if (
      !isNonNegInt(raw.changed_bytes) ||
      !Array.isArray(lost) ||
      !lost.every((c) => typeof c === "string")
    )
      return { ok: false, error: "replace_rom payload does not say what it changes" };
    return {
      ok: true,
      value: {
        kind: "replace_rom",
        blobSha256: raw.blob_sha256,
        sourceRev: raw.source_rev,
        changedBytes: raw.changed_bytes,
        capabilitiesLost: lost,
      },
    };
  }
  if (raw.kind === "revert_to_revision") {
    return isNonNegInt(raw.target_revision)
      ? { ok: true, value: { kind: "revert_to_revision", targetRevision: raw.target_revision } }
      : { ok: false, error: "invalid target_revision" };
  }
  if (raw.kind === "checkpoint_pin") {
    return isNonNegInt(raw.rev) && isNonEmpty(raw.label)
      ? { ok: true, value: { kind: "checkpoint_pin", rev: raw.rev, label: raw.label } }
      : { ok: false, error: "invalid checkpoint_pin payload" };
  }
  if (raw.kind === "checkpoint_rewind") {
    return isNonEmpty(raw.checkpoint_id)
      ? { ok: true, value: { kind: "checkpoint_rewind", checkpointId: raw.checkpoint_id } }
      : { ok: false, error: "invalid checkpoint_rewind payload" };
  }
  return { ok: false, error: `unknown proposal kind: ${raw.kind}` };
}

/** Where a proposal's first byte lands, or null when it is not a byte-level change. */
export function firstPatchOffset(patchJson: string): number | null {
  try {
    const raw: unknown = JSON.parse(patchJson);
    const first = isObj(raw) && Array.isArray(raw.patches) ? raw.patches[0] : null;
    return isObj(first) && isNonNegInt(first.offset) ? first.offset : null;
  } catch {
    return null;
  }
}

export function evaluateProposal(
  proposal: ProposalSummary,
  headRev: number,
  nowMs: number = Date.now(),
): ProposalEligibility {
  if (proposal.status !== "pending")
    return { eligible: false, reason: "consumed", label: `Already ${proposal.status}` };
  if (proposal.expires_at > 0 && Math.floor(nowMs / 1000) >= proposal.expires_at)
    return { eligible: false, reason: "expired", label: "Expired. Ask the agent for a new one" };
  if (proposal.expected_revision !== headRev) {
    return {
      eligible: false,
      reason: "stale",
      label: `Out of date: made for ${formatVersionLabel(proposal.expected_revision)}, the game is now ${formatVersionLabel(headRev)}`,
    };
  }
  if (!parseProposalPayload(proposal.patch_json).ok)
    return { eligible: false, reason: "invalid", label: "This suggestion can't be read" };
  return { eligible: true, reason: null, label: "Waiting for you" };
}

/** How many suggestions a person can still approve. */
export const countWaiting = (proposals: readonly ProposalSummary[], headRev: number): number =>
  proposals.filter((p) => evaluateProposal(p, headRev).eligible).length;

export function parseAgentFocusPayload(
  raw: unknown,
  seq: number,
  timestampMs: number,
): ParseResult<AgentFocus> {
  if (!isObj(raw) || !isNonEmpty(raw.entity_type) || !isNonEmpty(raw.entity_id))
    return { ok: false, error: "invalid agent.focus payload" };
  return {
    ok: true,
    value: {
      schemaId: raw.entity_type,
      entityId: raw.entity_id,
      summary: typeof raw.summary === "string" ? raw.summary : "",
      seq,
      timestampMs,
    },
  };
}

export function formatFieldValue(v?: FieldValue): string {
  if (!v) return "—";
  if (v.kind === "pointer") return formatPointer(v.value);
  if (v.kind === "bytes") return formatBytes(v.value);
  if (v.kind === "bool") return v.value ? "true" : "false";
  return String(v.value);
}

export const buildRevertProposePayload = (
  projectId: string,
  requestId: string,
  targetRevision: number,
  expectedRevision: number,
): Record<string, unknown> => ({
  id: `prop-revert-${requestId}`,
  project_id: projectId,
  request_id: requestId,
  target_revision: targetRevision,
  expected_revision: expectedRevision,
});
