import { Badge, Button, Switch } from "@kb.ui/react";
import {
  type ReactNode,
  type RefObject,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import { type EntityRecord, buildEntityProposePayload } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import { capabilityCopy } from "../shell/capabilityCopy";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel, versionInWords } from "../ui/versionLabel";
import { ByteChange } from "./ByteChange";
import { SuggestedRecordList } from "./SuggestedRecordList";
import { ShowBytes, WhatChanges } from "./WhatChanges";
import { isOutside } from "./bytePlaces";
import {
  type BytePatch,
  type Description,
  type ParsedProposalPayload,
  type RecordEdit,
  count,
  evaluateProposal,
  isEditTo,
  parseProposalPayload,
  patchesToShow,
  recordEditsIn,
} from "./model";
import { type SuggestedRecord, useSuggestedRecords } from "./useSuggestedRecords";
import {
  APPROVED_WITH_EDITS,
  commitEdit,
  newRequestId,
  revisionOf,
  whyNotSaved,
} from "./versionActions";
import "./approvals.css";

export interface ProposalCardProps {
  readonly proposal: ProposalSummary;
  readonly projectId: string;
  readonly headRev: number;
  /** How many bytes the game has. */
  readonly romSize?: number;
  readonly schemas?: readonly EntitySchema[];
  /** The record already open around this card, which goes first. */
  readonly openRecord?: EntityRecord;
  /** The name of the one record it changes, when it is known before the record is read. */
  readonly subject?: string;
  readonly client?: StudioClient;
  /** Names the checkpoint a suggestion would restore. */
  readonly checkpoints?: readonly CheckpointRecord[];
  readonly nowMs?: number;
  readonly links?: ReactNode;
  /** Takes keyboard focus if deciding here makes the whole card go away. */
  readonly focusAfter?: RefObject<HTMLElement | null>;
  readonly onOpenRecord?: (record: SuggestedRecord) => void;
  readonly onOpenBytes?: (offset: number) => void;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeApprove?: (run: () => void) => void;
  readonly onRejected?: (proposalId: string) => void | Promise<void>;
  /** Reports whether the card going away would lose the person's edits. */
  readonly onUnsavedChange?: (proposalId: string, unsaved: boolean, subject: string) => void;
}

/** `waiting` lasts until After has caught up with the edits. */
type Phase = "idle" | "waiting" | "approving" | "approved" | "rejecting";

function summarize(
  payload: Exclude<ParsedProposalPayload, { kind: "record_edits" | "byte_patches" }>,
  checkpoints: readonly CheckpointRecord[] = [],
): ReactNode {
  switch (payload.kind) {
    case "replace_rom":
      return `Replaces the whole game with a changed copy of ${versionInWords(payload.sourceRev)}. ${count(payload.changedBytes, "byte")} changed.`;
    case "revert_to_revision":
      return `Restores ${versionInWords(payload.targetRevision)} as a new version`;
    case "checkpoint_pin":
      return (
        <>
          Saves {versionInWords(payload.rev)} as the checkpoint "<bdi>{payload.label}</bdi>"
        </>
      );
    case "checkpoint_rewind": {
      const saved = checkpoints.find((c) => c.id === payload.checkpointId);
      if (!saved) return "Restores a checkpoint as a new version";
      return (
        <>
          Restores the checkpoint "<bdi>{saved.label}</bdi>" ({formatVersionLabel(saved.rev)}) as a
          new version
        </>
      );
    }
  }
}

const SUBJECTS: Readonly<Record<ParsedProposalPayload["kind"], string>> = {
  record_edits: "a record",
  byte_patches: "This suggestion doesn't say what it changes.",
  replace_rom: "the whole game",
  revert_to_revision: "an earlier version",
  checkpoint_pin: "a checkpoint",
  checkpoint_rewind: "a checkpoint",
};

/** What a suggestion for several records is about, or undefined when it changes just one. */
export const severalRecords = (edits: readonly RecordEdit[]): string | undefined =>
  edits.length > 1 ? count(edits.length, "record") : undefined;

/** Saving it could only fail. */
function whyOutside(
  patches: readonly BytePatch[],
  description: Description | null,
  romSize: number | undefined,
): ReactNode {
  const isOut = ({ offset, bytes }: BytePatch) =>
    isOutside({ offset, length: bytes.length }, romSize);
  if (!patches.some(isOut)) return null;
  const out = patches.flatMap((patch, i) => (isOut(patch) ? (description?.parts[i] ?? []) : []));
  const [first, ...others] = out;
  if (!first) return "Part of it is outside the game.";
  return (
    <>
      <bdi>{first.name}</bdi>
      {others.length > 0 && ` and ${count(others.length, "more part")}`}{" "}
      {others.length > 0 ? "are" : "is"} outside the game.
    </>
  );
}

/** "edit records", to follow "be able to". */
function asAction(kind: string) {
  const [name, action] = capabilityCopy(kind);
  return (action ?? name).replace(/^./, (first) => first.toLowerCase());
}

const sentence = (text: string) => (/[.!?]$/.test(text) ? text : `${text}.`);

/** Moves keyboard focus here if it was lost, and leaves it alone if it is somewhere. */
function keepFocus(place: RefObject<HTMLElement | null> | undefined) {
  if (document.activeElement === document.body) place?.current?.focus({ preventScroll: true });
}

/** The longest a timer can wait, in milliseconds. */
const MAX_WAIT = 2 ** 31 - 1;

/** Draws the card again when its suggestion expires, or when the returned function is called. */
function useExpiry({ status, expires_at }: ProposalSummary): () => void {
  const [, draw] = useReducer((times: number) => times + 1, 0);
  useEffect(() => {
    const left = expires_at * 1000 - Date.now();
    if (status !== "pending" || left <= 0 || left > MAX_WAIT) return;
    const timer = setTimeout(draw, left);
    return () => clearTimeout(timer);
  }, [status, expires_at]);
  return draw;
}

/** One suggestion: clear until approved, then filled with the project's colour. */
export function ProposalCard(p: ProposalCardProps) {
  const { proposal, projectId, headRev, romSize, schemas, openRecord, client, nowMs } = p;
  const [phase, setPhase] = useState<Phase>("idle");
  const [acked, setAcked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [wasWaiting] = useState(proposal.status === "pending");

  const parsed = useMemo(() => parseProposalPayload(proposal.patch_json), [proposal.patch_json]);
  const payload = parsed.ok ? parsed.value : null;
  const checkAgain = useExpiry(proposal);
  const eligibility = evaluateProposal(proposal, headRev, nowMs);
  const [wasEligible] = useState(eligibility.eligible);
  const saving = phase === "waiting" || phase === "approving";
  const busy = saving || phase === "rejecting";
  const saved = phase === "approved" || proposal.status === "committed";
  const open = proposal.status === "pending" && phase !== "approved";
  const recordEdits = useMemo(() => {
    const isOpen = (edit: RecordEdit) => Number(isEditTo(edit, openRecord));
    return [...recordEditsIn(parsed)].sort((a, b) => isOpen(b) - isOpen(a));
  }, [parsed, openRecord]);
  const suggestion = useSuggestedRecords({
    client,
    projectId,
    rev: proposal.expected_revision,
    suggested: recordEdits,
    schemas,
    open: open && eligibility.eligible,
    asSuggested: proposal.status === "committed",
  });
  const { records, loading, failed, refused, edited, editsToSave } = suggestion;
  const inBytes = payload?.kind === "byte_patches" ? payload : null;
  const description = inBytes?.description ?? null;
  const named = severalRecords(recordEdits) ?? p.subject ?? records[0]?.label;
  const unnamed = payload ? SUBJECTS[payload.kind] : "this game";
  const subject = named ?? unnamed;
  const words = description?.whatChanges;
  const title = words ?? named ?? unnamed.charAt(0).toUpperCase() + unnamed.slice(1);
  const changes = records.reduce((sum, { changeCount }) => sum + changeCount, 0);
  const listsRecords = records.length > 0 && records.every(({ schema }) => schema);

  const patches = useMemo(() => patchesToShow(parsed, schemas), [parsed, schemas]);
  const outside = useMemo(
    () => whyOutside(patches ?? [], description, romSize),
    [patches, description, romSize],
  );
  const notApprovable = eligibility.eligible ? outside : sentence(eligibility.label);

  const canSave =
    !!client &&
    eligibility.eligible &&
    outside === null &&
    open &&
    !loading &&
    refused === null &&
    (records.length === 0 || changes > 0) &&
    (!edited || editsToSave.length > 0) &&
    (payload?.kind !== "replace_rom" || acked);

  const { onUnsavedChange } = p;
  const unsaved = open && eligibility.eligible && suggestion.touched;
  useEffect(() => {
    onUnsavedChange?.(proposal.id, unsaved, subject);
    return () => onUnsavedChange?.(proposal.id, false, subject);
  }, [onUnsavedChange, proposal.id, unsaved, subject]);

  const target = { project_id: projectId, proposal_id: proposal.id };
  /** The runtime only commits what it staged, so an edited suggestion is staged as its own. */
  const approve = async (client: StudioClient) => {
    if (!edited) return client.invokeCommand("changes_commit", target);
    const [first] = editsToSave;
    if (!first) throw { code: "INVALID_PARAMS", message: "There is nothing to save" };
    const requestId = newRequestId("edit");
    const { schemaId, entityId, fields } = first;
    const staged =
      records.length === 1
        ? await client.invokeCommand(
            "entity_propose",
            buildEntityProposePayload(projectId, requestId, headRev, schemaId, entityId, fields),
          )
        : await client.invokeCommand("entity_batch_propose", {
            project_id: projectId,
            request_id: requestId,
            expected_revision: headRev,
            edits: editsToSave.map((edit) => ({
              schema_id: edit.schemaId,
              entity_id: edit.entityId,
              fields: edit.fields,
            })),
          });
    const answer = await commitEdit(client, projectId, staged);
    // The edit is already saved; a leftover original only shows as out of date.
    await reject(client, APPROVED_WITH_EDITS).catch(() => {});
    return answer;
  };
  const reject = (client: StudioClient, reason: string) =>
    client.invokeCommand("changes_reject", { ...target, reason });

  const run = async (client: StudioClient, accept: boolean) => {
    decidedHere.current = true;
    setError(null);
    setPhase(accept ? "approving" : "rejecting");
    try {
      if (accept) {
        const rev = revisionOf(await approve(client), headRev + 1);
        setPhase("approved");
        await p.onCommitted?.(rev);
      } else {
        await reject(client, "Rejected by user");
        setPhase("idle");
        await p.onRejected?.(proposal.id);
      }
    } catch (err) {
      setPhase("idle");
      // The card itself says when it has expired.
      if (accept && evaluateProposal(proposal, headRev, nowMs).reason === "expired") checkAgain();
      else setError(whyNotSaved(err));
    }
  };

  const startApproving = () => {
    setError(null);
    // It can have expired since the card was drawn, as after the computer slept.
    if (!evaluateProposal(proposal, headRev, nowMs).eligible) {
      checkAgain();
      // The pressed button is about to be turned off.
      card.current?.focus({ preventScroll: true });
      return;
    }
    decidedHere.current = true;
    // A second press can come before this one is drawn.
    setPhase((current) => (current === "idle" ? "waiting" : current));
  };
  // Waits for After, as only what it shows is saved. If previewing failed, every edit is.
  useEffect(() => {
    if (phase !== "waiting" || suggestion.updating) return;
    if (canSave && client) void run(client, true);
    else setPhase("idle");
  });

  // The pressed button goes away or is turned off, which would drop focus out of the card.
  const card = useRef<HTMLElement>(null);
  const decidedHere = useRef(false);
  useEffect(() => {
    if (!busy && decidedHere.current) keepFocus(card);
  }, [busy]);
  const { focusAfter } = p;
  useEffect(
    () => () => {
      if (decidedHere.current) keepFocus(focusAfter);
    },
    [focusAfter],
  );

  const word = saved
    ? "Approved"
    : saving
      ? "Saving"
      : eligibility.eligible
        ? "Suggested"
        : eligibility.reason === "expired"
          ? "Expired"
          : eligibility.reason === "invalid"
            ? "Can't be read"
            : "Out of date";
  const progress = saved
    ? "saved"
    : saving
      ? "saving"
      : eligibility.eligible
        ? "nothing saved yet"
        : "not saved";
  const outOfDate = open && !busy && !eligibility.eligible;
  const hasResult = records.some(({ preview }) => preview.before.outcome);
  const made = {
    client,
    projectId,
    rev: proposal.expected_revision,
    romSize,
    saved,
    compare: saved || saving || eligibility.eligible || eligibility.reason === "invalid",
  };
  const bytes = patches && <ByteChange {...made} patches={patches} onOpenBytes={p.onOpenBytes} />;

  return (
    <article
      ref={card}
      tabIndex={-1}
      className="crt-proposal-card"
      aria-label={inBytes ? `Suggestion: ${title}` : `Suggestion for ${subject}`}
      // Turned down, it lifts away. Approved, it goes into the game below it.
      data-leave={saved ? "sink" : "lift"}
      data-out-of-date={outOfDate || undefined}
      data-just-outdated={(outOfDate && wasEligible) || undefined}
      data-just-saved={(saved && wasWaiting) || undefined}
    >
      <div className="crt-inspector-bar">
        <h4 className="crt-proposal-title crt-voice-names">{words ? <bdi>{words}</bdi> : title}</h4>
        <Badge appearance="plain" preserveCase>
          {word}
        </Badge>
      </div>
      {open && !busy && notApprovable !== null && (
        <SlimAlert tone="warning" title="Can't be approved.">
          {notApprovable}
        </SlimAlert>
      )}
      {failed !== null && failed !== refused && !hasResult && (
        <SlimAlert tone="warning" title="Can't show this yet.">
          {sentence(failed)}
        </SlimAlert>
      )}
      {loading ? (
        <p className="crt-proposal-summary">Loading…</p>
      ) : (
        <SuggestedRecordList
          suggestion={suggestion}
          locked={!open || busy || !eligibility.eligible}
          waiting={busy}
          saved={saved}
          outdated={outOfDate && eligibility.reason === "stale"}
          onOpenRecord={p.onOpenRecord}
        />
      )}
      {payload && payload.kind !== "record_edits" && payload.kind !== "byte_patches" && (
        <p className="crt-proposal-summary">{summarize(payload, p.checkpoints)}</p>
      )}
      {inBytes && description && (
        <WhatChanges {...made} patches={inBytes.patches} parts={description.parts} />
      )}
      {inBytes ? <ShowBytes>{bytes}</ShowBytes> : bytes}
      {payload?.kind === "replace_rom" && open && (
        <>
          {payload.capabilitiesLost.length > 0 && (
            <SlimAlert tone="warning" title="You would no longer be able to:">
              {payload.capabilitiesLost.map(asAction).join(", ")}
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
        {/* A single record already says it beside its value. */}
        {open && eligibility.eligible && refused !== null && (failed || records.length > 1) && (
          <SlimAlert tone="warning" title="Can't be approved.">
            {sentence(refused)}
          </SlimAlert>
        )}
        {error && (
          <SlimAlert tone="danger" title="That didn't work.">
            {error}
          </SlimAlert>
        )}
        <div className="crt-proposal-links">
          {listsRecords && !loading && (
            <output className="wb-palette-meta">
              {changes === 0 ? "No changes" : `${count(changes, "change")}, ${progress}`}
            </output>
          )}
          {records.length === 1 && p.onOpenRecord && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => records[0] && p.onOpenRecord?.(records[0])}
            >
              Open record
            </Button>
          )}
          {p.links}
        </div>
        {open && (
          <div className="crt-proposal-actions">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="crt-reject-btn"
              disabled={!client || busy}
              loading={phase === "rejecting"}
              onClick={() => client && void run(client, false)}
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
              disabled={!canSave || busy}
              loading={saving}
              onClick={() =>
                p.onBeforeApprove ? p.onBeforeApprove(startApproving) : startApproving()
              }
            >
              {edited ? "Approve with edits" : "Approve"}
            </Button>
          </div>
        )}
      </div>
    </article>
  );
}
