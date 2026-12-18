import { Badge, Button, Callout, Switch } from "@kb.ui/react";
import { useState } from "react";
import type { EntityRecord } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { CastSurface } from "../ui/cast/CastSurface";
import { CastValue } from "../ui/cast/CastValue";
import type { SchemeId } from "../ui/schemes";
import { evaluateProposal, formatFieldValue, parseProposalPayload } from "./model";
import "./approvals.css";

export interface ProposalReviewBarProps {
  readonly projectId: string;
  readonly headRev: number;
  readonly schema: EntitySchema;
  readonly record: EntityRecord;
  readonly proposals: readonly ProposalSummary[];
  readonly client?: StudioClient;
  readonly scheme?: SchemeId;
  readonly nowMs?: number;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onRejected?: (proposalId: string) => void | Promise<void>;
}

type ActionState = "idle" | "approving" | "approved" | "rejecting";
const parseRev = (res: unknown, fallback: number) =>
  typeof res === "object" && res !== null && "rev" in res && typeof res.rev === "number"
    ? res.rev
    : fallback;

function ProposalCard(
  p: Omit<ProposalReviewBarProps, "proposals"> & { readonly proposal: ProposalSummary },
) {
  const { proposal, projectId, headRev, schema, record, client, scheme, nowMs } = p;
  const [action, setAction] = useState<ActionState>("idle");
  const [ackedRom, setAckedRom] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const parsed = parseProposalPayload(proposal.patch_json);
  const eligibility = evaluateProposal(proposal, headRev, nowMs);
  const isReplaceRom = parsed.ok && parsed.value.kind === "replace_rom";
  const busy = action === "approving" || action === "rejecting";
  const canApprove =
    Boolean(client) &&
    eligibility.eligible &&
    action !== "approved" &&
    !busy &&
    (!isReplaceRom || ackedRom);

  const handleApprove = async () => {
    if (!client || busy) return;
    const check = evaluateProposal(proposal, headRev, nowMs);
    if (!check.eligible) {
      setError(check.label);
      return;
    }
    setError(null);
    setAction("approving");
    try {
      const res = await client.invokeCommand("changes_commit", {
        project_id: projectId,
        proposal_id: proposal.id,
      });
      setAction("approved");
      await p.onCommitted?.(parseRev(res, headRev + 1));
    } catch (err) {
      setAction("idle");
      setError(parseErrorPayload(err).message);
    }
  };

  const handleReject = async () => {
    if (!client || busy) return;
    setError(null);
    setAction("rejecting");
    try {
      await client.invokeCommand("changes_reject", {
        project_id: projectId,
        proposal_id: proposal.id,
        reason: "Rejected by user",
      });
      await p.onRejected?.(proposal.id);
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setAction("idle");
    }
  };

  const castStatus =
    action === "approved" || action === "approving"
      ? "approved"
      : eligibility.eligible
        ? "suggested"
        : "sealed";
  const castSurfaceState =
    castStatus === "suggested" ? "clear" : castStatus === "approved" ? "filled" : "sealed";

  return (
    <article className="crt-proposal-card" aria-label={`Proposal ${proposal.id}`}>
      <div className="crt-proposal-head">
        <span className="crt-voice-names">Agent suggestion</span>
        <Badge tone={eligibility.eligible ? "info" : "warning"} appearance="chip" mono preserveCase>
          {eligibility.eligible ? "Pending" : eligibility.reason}
        </Badge>
      </div>
      {!eligibility.eligible && (
        <Callout tone="warning" title="Cannot approve" icon="WARN">
          {eligibility.label}
        </Callout>
      )}
      {error && (
        <Callout tone="danger" role="alert" title="Action failed" icon="ERR">
          {error}
        </Callout>
      )}
      {parsed.ok && parsed.value.kind === "entity_fields" && (
        <div className="crt-proposal-diff">
          {Object.entries(parsed.value.fields).map(([name, nextVal]) => {
            const label = schema.fields.find((f) => f.name === name)?.label ?? name;
            const isNum = nextVal.kind === "u8" || nextVal.kind === "u16" || nextVal.kind === "u32";
            return (
              <div key={name} className="crt-diff-row">
                <span className="wb-palette-meta crt-voice-counts">
                  Before: <strong>{formatFieldValue(record.fields[name])}</strong>
                </span>
                {isNum ? (
                  <CastValue
                    label={label}
                    value={nextVal.value}
                    onValueChange={() => {}}
                    status={castStatus}
                    scheme={scheme}
                    readOnly
                  />
                ) : (
                  <CastSurface state={castSurfaceState} scheme={scheme}>
                    <span className="crt-voice-names">{label}: </span>
                    <span className="crt-voice-counts">{formatFieldValue(nextVal)}</span>
                  </CastSurface>
                )}
              </div>
            );
          })}
        </div>
      )}
      {parsed.ok && parsed.value.kind === "byte_patches" && (
        <p className="wb-palette-meta crt-voice-counts">
          {`${parsed.value.patchCount} byte ${parsed.value.patchCount === 1 ? "patch" : "patches"} · ${parsed.value.totalBytes.toLocaleString("en-US")} bytes`}
        </p>
      )}
      {parsed.ok && parsed.value.kind === "replace_rom" && (
        <div className="crt-diff-row">
          <p className="wb-palette-meta crt-voice-counts">
            {`ROM replacement from r${parsed.value.sourceRev} · ${parsed.value.blobSha256.slice(0, 12)}${parsed.value.changedBytes !== null ? ` · ${parsed.value.changedBytes.toLocaleString("en-US")} bytes changed` : ""}`}
          </p>
          {parsed.value.capabilitiesLost.length > 0 && (
            <Callout tone="warning" title="Capabilities lost" icon="WARN">
              {parsed.value.capabilitiesLost.join(", ")}
            </Callout>
          )}
          <Switch
            size="sm"
            label="Acknowledge ROM replacement summary"
            checked={ackedRom}
            disabled={!eligibility.eligible || busy}
            onCheckedChange={setAckedRom}
          />
        </div>
      )}
      {parsed.ok && parsed.value.kind === "revert_to_revision" && (
        <p className="wb-palette-meta crt-voice-counts">
          {`Restore r${parsed.value.targetRevision} as a new forward revision`}
        </p>
      )}
      <div className="crt-proposal-actions">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          className="crt-reject-btn"
          disabled={!client || busy}
          loading={action === "rejecting"}
          onClick={() => void handleReject()}
        >
          <svg
            width="12"
            height="12"
            viewBox="0 0 12 12"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            aria-hidden="true"
          >
            <path d="M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5" />
          </svg>
          <span>Reject</span>
        </Button>
        <Button
          type="button"
          variant="primary"
          size="sm"
          disabled={!canApprove}
          loading={action === "approving"}
          onClick={() => void handleApprove()}
        >
          Approve &amp; Materialize
        </Button>
      </div>
    </article>
  );
}

export function ProposalReviewBar(props: ProposalReviewBarProps) {
  const visible = props.proposals.filter((p) => {
    if (p.status !== "pending") return false;
    const parsed = parseProposalPayload(p.patch_json);
    if (parsed.ok && parsed.value.kind === "entity_fields") {
      return parsed.value.schemaId === props.schema.id && parsed.value.entityId === props.record.id;
    }
    return true;
  });
  if (visible.length === 0) return null;
  return (
    <section className="crt-proposal-list" aria-label="Pending proposals">
      {visible.map((proposal) => (
        <ProposalCard key={proposal.id} {...props} proposal={proposal} />
      ))}
    </section>
  );
}
