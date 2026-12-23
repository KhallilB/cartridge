import { Badge, Button, Switch } from "@kb.ui/react";
import { type ReactNode, useId, useState } from "react";
import {
  type EntityRecord,
  type FieldValue,
  buildEntityProposePayload,
  recordLabels,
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
  type RecordEdit,
  evaluateProposal,
  formatFieldValue,
  isEditTo,
  parseProposalPayload,
  recordEditsIn,
} from "./model";
import { commitStaged, newRequestId, proposalIdOf, revisionOf } from "./versionActions";
import "./approvals.css";

/** Stored with the original suggestion once an edited version of it was approved instead. */
export const APPROVED_WITH_EDITS = "Approved with edits";

export interface ProposalCardProps {
  readonly proposal: ProposalSummary;
  readonly projectId: string;
  readonly headRev: number;
  readonly schemas?: readonly EntitySchema[];
  /** The records it changes, as they are now. A missing one shows only its new values. */
  readonly records?: readonly EntityRecord[];
  /** The name of the one record it changes. */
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
  record_edits: "a record",
  byte_patches: "raw bytes",
  replace_rom: "the whole game",
  revert_to_revision: "an earlier version",
  checkpoint_pin: "a checkpoint",
  checkpoint_rewind: "a checkpoint",
};

/** What a suggestion for several records is about, or undefined when it changes just one. */
export const severalRecords = (edits: readonly RecordEdit[]): string | undefined =>
  edits.length > 1 ? count(edits.length, "record") : undefined;

/** What to call each record these edits change. One not read yet goes by its kind and number. */
export function editedRecordLabels(
  edits: readonly RecordEdit[],
  schemas: readonly EntitySchema[] = [],
  records: readonly EntityRecord[] = [],
): readonly string[] {
  const read = (edit: RecordEdit) =>
    records.find((r) => isEditTo(edit, r)) ?? {
      schema_id: edit.schemaId,
      id: edit.entityId,
      fields: {},
    };
  return recordLabels(schemas, edits.map(read));
}

/** One suggestion: clear until approved, then filled with the project's colour. */
export function ProposalCard(p: ProposalCardProps) {
  const { proposal, projectId, headRev, schemas, records, client, scheme, nowMs } = p;
  const headingId = useId();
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
  const recordEdits = recordEditsIn(parsed);
  const [first] = recordEdits;
  const several = recordEdits.length > 1;
  const labels = editedRecordLabels(recordEdits, schemas, records);
  const subject =
    severalRecords(recordEdits) ?? p.subject ?? (payload ? SUBJECTS[payload.kind] : "this game");

  const fieldOf = (schemaId: string | undefined, name: string) =>
    schemas?.find((s) => s.id === schemaId)?.fields.find((f) => f.name === name);
  const edited = Object.keys(edits).length > 0;
  const invalid = Object.entries(edits).some(([name, value]) => {
    const field = fieldOf(first?.schemaId, name);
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
    if (!edited || !first) {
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
        first.schemaId,
        first.entityId,
        { ...first.fields, ...edits },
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
        : eligibility.reason === "invalid"
          ? "Can't be read"
          : "Out of date";

  const diffRow = (edit: RecordEdit, name: string, value: FieldValue) => {
    const field = fieldOf(edit.schemaId, name);
    const record = records?.find((r) => isEditTo(edit, r));
    const label = field?.label ?? name;
    const before = formatFieldValue(record?.fields[name]);
    const next = edits[name] ?? value;
    const bounds = field ? resolveIntBounds(field) : null;
    const editable =
      !several && open && !busy && eligibility.eligible && field?.constraints.readonly === false;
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
      {recordEdits.map((edit, i) => {
        const rows = Object.entries(edit.fields).map(([name, value]) => diffRow(edit, name, value));
        return (
          <div
            key={`${edit.schemaId}:${edit.entityId}`}
            className="crt-proposal-diff"
            role={several ? "group" : undefined}
            aria-labelledby={several ? `${headingId}-${i}` : undefined}
          >
            {several && (
              <h5 id={`${headingId}-${i}`} className="crt-proposal-title crt-voice-names">
                {labels[i]}
              </h5>
            )}
            {rows}
          </div>
        );
      })}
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
