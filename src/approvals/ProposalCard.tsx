import { Badge, Button, Switch } from "@kb.ui/react";
import { type ReactNode, useState } from "react";
import {
  type EntityRecord,
  type FieldValue,
  buildEntityProposePayload,
  resolveIntBounds,
  validateFieldValue,
} from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import { SlimAlert } from "../ui/SlimAlert";
import { CastSurface } from "../ui/cast/CastSurface";
import { CastValue } from "../ui/cast/CastValue";
import type { CastMaterialState, CastValueStatus } from "../ui/cast/types";
import type { SchemeId } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import {
  type ParsedProposalPayload,
  evaluateProposal,
  formatFieldValue,
  parseProposalPayload,
} from "./model";
import { commitStaged, newRequestId, proposalIdOf, revisionOf } from "./versionActions";
import "./approvals.css";

/** Stored with the original suggestion once an edited version of it was approved instead. */
export const APPROVED_WITH_EDITS = "Approved with edits";

export interface ProposalCardProps {
  readonly proposal: ProposalSummary;
  readonly projectId: string;
  readonly headRev: number;
  readonly schema?: EntitySchema;
  readonly record?: EntityRecord;
  /** What the suggestion is about, such as the record's name. */
  readonly subject?: string;
  readonly client?: StudioClient;
  /** Names the checkpoint a suggestion would restore. */
  readonly checkpoints?: readonly CheckpointRecord[];
  readonly scheme?: SchemeId;
  readonly nowMs?: number;
  readonly links?: ReactNode;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeApprove?: (run: () => void) => void;
  readonly onRejected?: (proposalId: string) => void | Promise<void>;
}

type Phase = "idle" | "approving" | "approved" | "rejecting";

const MATERIAL: Readonly<Record<CastValueStatus, CastMaterialState>> = {
  suggested: "clear",
  approved: "filled",
  sealed: "sealed",
};
const count = (n: number, one: string) =>
  `${n.toLocaleString("en-US")} ${one}${n === 1 ? "" : "s"}`;

function summarize(
  payload: ParsedProposalPayload | null,
  checkpoints: readonly CheckpointRecord[] = [],
): string | null {
  switch (payload?.kind) {
    case "byte_patches":
      return `Changes ${count(payload.totalBytes, "byte")} in ${count(payload.patchCount, "place")}`;
    case "replace_rom":
      return `Replaces the whole game file, made from ${formatVersionLabel(payload.sourceRev)}. ${count(payload.changedBytes, "byte")} changed.`;
    case "revert_to_revision":
      return `Restores ${formatVersionLabel(payload.targetRevision)} as a new version`;
    case "checkpoint_pin":
      return `Saves ${formatVersionLabel(payload.rev)} as the checkpoint "${payload.label}"`;
    case "checkpoint_rewind": {
      const saved = checkpoints.find((c) => c.id === payload.checkpointId);
      const name = saved
        ? `the checkpoint "${saved.label}" (${formatVersionLabel(saved.rev)})`
        : `checkpoint ${payload.checkpointId}`;
      return `Restores ${name} as a new version`;
    }
    default:
      return null;
  }
}

const SUBJECTS: Readonly<Record<ParsedProposalPayload["kind"], string>> = {
  entity_fields: "a record",
  byte_patches: "raw bytes",
  replace_rom: "the whole game",
  revert_to_revision: "an earlier version",
  checkpoint_pin: "a checkpoint",
  checkpoint_rewind: "a checkpoint",
};

/** One suggestion: clear until approved, then filled with the project's colour. */
export function ProposalCard(p: ProposalCardProps) {
  const { proposal, projectId, headRev, schema, record, client, scheme, nowMs } = p;
  const [phase, setPhase] = useState<Phase>("idle");
  const [acked, setAcked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [edits, setEdits] = useState<Readonly<Record<string, FieldValue>>>({});

  const parsed = parseProposalPayload(proposal.patch_json);
  const payload = parsed.ok ? parsed.value : null;
  const eligibility = evaluateProposal(proposal, headRev, nowMs);
  const busy = phase === "approving" || phase === "rejecting";
  const decided = phase === "approving" || phase === "approved" || proposal.status === "committed";
  const open = proposal.status === "pending" && phase !== "approved";
  const subject = p.subject ?? (payload ? SUBJECTS[payload.kind] : "this game");

  const fieldOf = (name: string) => schema?.fields.find((f) => f.name === name);
  const edited = Object.keys(edits).length > 0;
  const invalid = Object.entries(edits).some(([name, value]) => {
    const field = fieldOf(name);
    return !field || validateFieldValue(field, value) !== null;
  });
  const canApprove =
    !!client &&
    eligibility.eligible &&
    open &&
    !busy &&
    !invalid &&
    (payload?.kind !== "replace_rom" || acked);

  /** The runtime only commits what it staged, so an edited value is staged as its own suggestion. */
  const approve = async () => {
    if (!client) return;
    if (!edited || payload?.kind !== "entity_fields") {
      return client.invokeCommand("changes_commit", {
        project_id: projectId,
        proposal_id: proposal.id,
      });
    }
    const staged = await client.invokeCommand(
      "entity_propose",
      buildEntityProposePayload(
        projectId,
        newRequestId("edit"),
        headRev,
        payload.schemaId,
        payload.entityId,
        { ...payload.fields, ...edits },
      ),
    );
    const id = proposalIdOf(staged);
    if (!id) throw { code: "INVALID_RESPONSE", message: "Your edit couldn't be prepared" };
    const answer = await commitStaged(client, projectId, id);
    // The edit is already saved; a leftover original only shows as out of date.
    await reject(APPROVED_WITH_EDITS).catch(() => {});
    return answer;
  };
  const reject = async (reason: string) =>
    client?.invokeCommand("changes_reject", {
      project_id: projectId,
      proposal_id: proposal.id,
      reason,
    });

  const run = async (accept: boolean) => {
    if (!client || busy) return;
    // It can expire while the card is on screen.
    const now = evaluateProposal(proposal, headRev, nowMs);
    if (accept && !now.eligible) return setError(now.label);
    setError(null);
    setPhase(accept ? "approving" : "rejecting");
    try {
      if (accept) {
        const rev = revisionOf(await approve(), headRev + 1);
        setPhase("approved");
        await p.onCommitted?.(rev);
      } else {
        await reject("Rejected by user");
        setPhase("idle");
        await p.onRejected?.(proposal.id);
      }
    } catch (err) {
      setPhase("idle");
      setError(parseErrorPayload(err).message);
    }
  };

  const status: CastValueStatus = decided
    ? "approved"
    : eligibility.eligible
      ? "suggested"
      : "sealed";
  const word = decided
    ? phase === "approving"
      ? "Saving"
      : "Approved"
    : eligibility.eligible
      ? "Suggested"
      : eligibility.reason === "expired"
        ? "Expired"
        : "Out of date";

  const diffRow = ([name, value]: readonly [string, FieldValue]) => {
    const field = fieldOf(name);
    const label = field?.label ?? name;
    const before = formatFieldValue(record?.fields[name]);
    const next = edits[name] ?? value;
    const bounds = field ? resolveIntBounds(field) : null;
    const editable = open && !busy && eligibility.eligible && field?.constraints.readonly === false;
    return (
      <div key={name} className="crt-diff-row">
        <span className="crt-diff-label crt-voice-names">{label}</span>
        {decided ? (
          <span className="crt-diff-was crt-voice-counts">{before}</span>
        ) : (
          <CastSurface state="filled" scheme={scheme} className="crt-diff-now">
            <span className="crt-sr-only">Now </span>
            <span className="crt-voice-counts">{before}</span>
          </CastSurface>
        )}
        <span className="crt-diff-arrow" aria-hidden="true">
          →
        </span>
        {next.kind === "u8" || next.kind === "u16" || next.kind === "u32" ? (
          <CastValue
            label={label}
            value={next.value}
            min={bounds?.min}
            max={bounds?.max}
            onValueChange={(typed) => {
              if (typed === null) return;
              setEdits(({ [name]: _, ...rest }) =>
                value.kind === next.kind && value.value === typed
                  ? rest
                  : { ...rest, [name]: { kind: next.kind, value: typed } },
              );
            }}
            status={status}
            scheme={scheme}
            readOnly={!editable}
          />
        ) : (
          <CastSurface state={MATERIAL[status]} scheme={scheme}>
            <span className="crt-voice-counts">{formatFieldValue(next)}</span>
          </CastSurface>
        )}
      </div>
    );
  };

  const summary = summarize(payload, p.checkpoints);
  return (
    <article className="crt-proposal-card" aria-label={`Suggestion for ${subject}`}>
      <div className="crt-inspector-bar">
        <h4 className="crt-proposal-title crt-voice-names">{subject}</h4>
        <Badge appearance="plain" preserveCase>
          {word}
        </Badge>
      </div>
      {open && !busy && !eligibility.eligible && (
        <SlimAlert tone="warning" title="Can't be approved.">
          {eligibility.label}.
        </SlimAlert>
      )}
      {error && (
        <SlimAlert tone="danger" title="That didn't work.">
          {error}
        </SlimAlert>
      )}
      {payload?.kind === "entity_fields" && (
        <div className="crt-proposal-diff">{Object.entries(payload.fields).map(diffRow)}</div>
      )}
      {summary && <p className="crt-proposal-summary">{summary}</p>}
      {payload?.kind === "replace_rom" && open && (
        <>
          {payload.capabilitiesLost.length > 0 && (
            <SlimAlert tone="warning" title="You would lose:">
              {payload.capabilitiesLost.join(", ")}
            </SlimAlert>
          )}
          <Switch
            size="sm"
            label="I understand this replaces the whole game"
            checked={acked}
            disabled={!eligibility.eligible || busy}
            onCheckedChange={setAcked}
          />
        </>
      )}
      <div className="crt-proposal-foot">
        <div className="crt-proposal-links">{p.links}</div>
        {open && (
          <>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="crt-reject-btn"
              disabled={!client || busy}
              loading={phase === "rejecting"}
              onClick={() => void run(false)}
            >
              <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                <path
                  d="M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5"
                  stroke="currentColor"
                  strokeWidth="1.5"
                />
              </svg>
              <span>Reject</span>
            </Button>
            <Button
              type="button"
              variant="primary"
              size="sm"
              disabled={!canApprove}
              loading={phase === "approving"}
              onClick={() =>
                p.onBeforeApprove ? p.onBeforeApprove(() => void run(true)) : void run(true)
              }
            >
              {edited ? "Approve with edits" : "Approve"}
            </Button>
          </>
        )}
      </div>
    </article>
  );
}
