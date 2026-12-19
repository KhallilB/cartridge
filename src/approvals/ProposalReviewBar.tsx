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
  readonly proposals: readonly ProposalSummary[];
  readonly proposalId?: string;
  readonly scope?: "entity" | "project";
  readonly schema?: EntitySchema;
  readonly record?: EntityRecord;
  readonly client?: StudioClient;
  readonly scheme?: SchemeId;
  readonly nowMs?: number;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeApprove?: (run: () => void) => void;
  readonly onRejected?: (proposalId: string) => void | Promise<void>;
}

const NOOP = () => {};
const nextRevOf = (res: unknown, fb: number) =>
  typeof res === "object" && res !== null && "rev" in res && typeof res.rev === "number"
    ? res.rev
    : fb;

function ProposalCard(
  p: Omit<ProposalReviewBarProps, "proposals"> & { readonly proposal: ProposalSummary },
) {
  const { proposal, projectId, headRev, schema, record, client, scheme, nowMs } = p;
  const [act, setAct] = useState<"idle" | "approving" | "approved" | "rejecting">("idle");
  const [acked, setAcked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const parsed = parseProposalPayload(proposal.patch_json);
  const elig = evaluateProposal(proposal, headRev, nowMs);
  const busy = act === "approving" || act === "rejecting";
  const payload = parsed.ok ? parsed.value : null;
  const okApprove =
    !!client &&
    elig.eligible &&
    act !== "approved" &&
    !busy &&
    (payload?.kind !== "replace_rom" || acked);

  const run = async (approve: boolean) => {
    if (!client || busy) return;
    if (approve && !evaluateProposal(proposal, headRev, nowMs).eligible)
      return setError(elig.label);
    setError(null);
    setAct(approve ? "approving" : "rejecting");
    try {
      const cmd = approve ? "changes_commit" : "changes_reject";
      const base = { project_id: projectId, proposal_id: proposal.id };
      const res = await client.invokeCommand(
        cmd,
        approve ? base : { ...base, reason: "Rejected by user" },
      );
      setAct(approve ? "approved" : "idle");
      await (approve ? p.onCommitted?.(nextRevOf(res, headRev + 1)) : p.onRejected?.(proposal.id));
    } catch (err) {
      setAct("idle");
      setError(parseErrorPayload(err).message);
    }
  };

  const cast =
    act === "approved" || act === "approving" ? "approved" : elig.eligible ? "suggested" : "sealed";
  const surf = cast === "suggested" ? "clear" : cast === "approved" ? "filled" : "sealed";
  const summary =
    payload?.kind === "byte_patches"
      ? `${payload.patchCount} byte ${payload.patchCount === 1 ? "patch" : "patches"} · ${payload.totalBytes.toLocaleString("en-US")} bytes`
      : payload?.kind === "replace_rom"
        ? `ROM replacement from r${payload.sourceRev} · ${payload.blobSha256.slice(0, 12)} · ${payload.changedBytes.toLocaleString("en-US")} bytes changed`
        : payload?.kind === "revert_to_revision"
          ? `Restore r${payload.targetRevision} as a new forward revision`
          : payload?.kind === "checkpoint_pin"
            ? `Pin r${payload.rev} as checkpoint "${payload.label}"`
            : payload?.kind === "checkpoint_rewind"
              ? `Rewind to checkpoint ${payload.checkpointId} as a new forward revision`
              : null;

  return (
    <article className="crt-proposal-card" aria-label={`Proposal ${proposal.id}`}>
      <div className="crt-inspector-bar">
        <span className="crt-voice-names">Agent suggestion</span>
        <Badge tone={elig.eligible ? "info" : "warning"} appearance="chip" mono preserveCase>
          {elig.eligible ? "Pending" : elig.reason}
        </Badge>
      </div>
      {!elig.eligible && (
        <Callout tone="warning" title="Cannot approve" icon="WARN">
          {elig.label}
        </Callout>
      )}
      {error && (
        <Callout tone="danger" role="alert" title="Action failed" icon="ERR">
          {error}
        </Callout>
      )}
      {payload?.kind === "entity_fields" && (
        <div className="crt-proposal-diff">
          {Object.entries(payload.fields).map(([name, val]) => {
            const label = schema?.fields.find((f) => f.name === name)?.label ?? name;
            return (
              <div key={name} className="crt-diff-row">
                <span className="wb-palette-meta crt-voice-counts">
                  Before: <strong>{formatFieldValue(record?.fields[name])}</strong>
                </span>
                {val.kind === "u8" || val.kind === "u16" || val.kind === "u32" ? (
                  <CastValue
                    label={label}
                    value={val.value}
                    onValueChange={NOOP}
                    status={cast}
                    scheme={scheme}
                    readOnly
                  />
                ) : (
                  <CastSurface state={surf} scheme={scheme}>
                    <span className="crt-voice-names">{label}: </span>
                    <span className="crt-voice-counts">{formatFieldValue(val)}</span>
                  </CastSurface>
                )}
              </div>
            );
          })}
        </div>
      )}
      {summary && <p className="wb-palette-meta crt-voice-counts">{summary}</p>}
      {payload?.kind === "replace_rom" && (
        <>
          {payload.capabilitiesLost.length > 0 && (
            <Callout tone="warning" title="Capabilities lost" icon="WARN">
              {payload.capabilitiesLost.join(", ")}
            </Callout>
          )}
          <Switch
            size="sm"
            label="Acknowledge ROM replacement summary"
            checked={acked}
            disabled={!elig.eligible || busy}
            onCheckedChange={setAcked}
          />
        </>
      )}
      <div className="crt-inspector-bar">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          className="crt-reject-btn"
          disabled={!client || busy}
          loading={act === "rejecting"}
          onClick={() => void run(false)}
        >
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5" stroke="currentColor" strokeWidth="1.5" />
          </svg>
          <span>Reject</span>
        </Button>
        <Button
          type="button"
          variant="primary"
          size="sm"
          disabled={!okApprove}
          loading={act === "approving"}
          onClick={() =>
            p.onBeforeApprove ? p.onBeforeApprove(() => void run(true)) : void run(true)
          }
        >
          Approve &amp; Materialize
        </Button>
      </div>
    </article>
  );
}

export function ProposalReviewBar(props: ProposalReviewBarProps) {
  const scope = props.scope ?? (props.schema && props.record ? "entity" : "project");
  const visible = props.proposals.filter((p) => {
    if (p.status !== "pending") return false;
    if (props.proposalId !== undefined) return p.id === props.proposalId;
    const parsed = parseProposalPayload(p.patch_json);
    if (parsed.ok && parsed.value.kind === "entity_fields") {
      return (
        scope === "entity" &&
        parsed.value.schemaId === props.schema?.id &&
        parsed.value.entityId === props.record?.id
      );
    }
    return scope === "project";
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
