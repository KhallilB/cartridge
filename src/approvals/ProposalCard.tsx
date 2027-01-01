import { Badge, Button, Switch } from "@kb.ui/react";
import {
  type ReactNode,
  type RefObject,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { EntityRecord } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import type { PreviewRecord } from "../outcome/model";
import { capabilityCopy } from "../shell/capabilityCopy";
import { SlimAlert } from "../ui/SlimAlert";
import { ignoreHeld } from "../ui/ignoreHeld";
import { ByteChange } from "./ByteChange";
import { SuggestedMaps } from "./SuggestedMaps";
import { type PeopleSteps, SuggestedPeople } from "./SuggestedPeople";
import { SuggestedRecordList } from "./SuggestedRecordList";
import { ShowBytes, WhatChanges } from "./WhatChanges";
import { type AdjustmentStore, type Decision, useAdjustmentStore } from "./adjustments";
import { isOutside } from "./bytePlaces";
import {
  type BytePatch,
  type Description,
  OLDER_APPROVED,
  type RecordEdit,
  count,
  evaluateProposal,
  heldOver,
  isEditTo,
  parseProposalPayload,
  patchesToShow,
  recordEditsIn,
  stagedByPlayer,
} from "./model";
import { approveWords, nameOf, peopleIn, personAt } from "./people";
import { usePointedCard } from "./pointedAt";
import { ReviewedOnMap } from "./reviewedOnMap";
import { SUBJECTS, severalRecords, summarize } from "./suggestionWords";
import { useExpiry } from "./useExpiry";
import { type SuggestedRecord, useSuggestedRecords } from "./useSuggestedRecords";
import {
  APPROVED_WITH_EDITS,
  commitEdit,
  revisionOf,
  stageEdits,
  whyNotSaved,
} from "./versionActions";
import "./approvals.css";

export interface ProposalCardProps {
  readonly proposal: ProposalSummary;
  /** Goes before the title. */
  readonly lead?: ReactNode;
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
  /** What the person changed in this project's suggestions. */
  readonly adjustments?: AdjustmentStore;
  /** Names the checkpoint a suggestion would restore. */
  readonly checkpoints?: readonly CheckpointRecord[];
  readonly nowMs?: number;
  readonly links?: ReactNode;
  /** What to choose first. It takes the place of Reject and Approve. */
  readonly choice?: ReactNode;
  /** Takes keyboard focus if the card goes away with it, or by a decision made here. */
  readonly focusAfter?: RefObject<HTMLElement | null>;
  readonly onOpenRecord?: (record: SuggestedRecord) => void;
  readonly onOpenBytes?: (offset: number) => void;
  /** Reviews it on the map where one of its records has a place. */
  readonly onShowOnMap?: ((mapId: string) => void) | undefined;
  /** Shows several people one at a time, with a way from one to the next. */
  readonly steps?: PeopleSteps;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  /** `after` is what each record will be. */
  readonly onBeforeApprove?: (run: () => void, after: readonly PreviewRecord[]) => void;
  readonly onRejected?: (proposalId: string) => void | Promise<void>;
  /** Reports half-typed text, which goes away with the card. `adjustments` keeps the rest. */
  readonly onUnsavedChange?: (proposalId: string, unsaved: boolean, subject: string) => void;
  /** Reports whether it holds the person's edits, or what came of a button they pressed. */
  readonly onInUse?: (proposalId: string, inUse: boolean) => void;
}

/** `waiting` lasts until After has caught up with the edits. */
type Phase = "idle" | "waiting" | "approving" | "approved" | "rejecting";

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

/** Whether `resolved` drops any field still present in `checked`, so lost edits must be rechecked. */
function mayLoseMore(
  checked: readonly PreviewRecord[],
  resolved: readonly PreviewRecord[],
): boolean {
  return resolved.some((record) => {
    if (record.after === null || record.error !== null) return false;
    const prev = checked.find(
      (each) => each.schema_id === record.schema_id && each.entity_id === record.entity_id,
    );
    if (!prev?.after || prev.error !== null) return true;
    const kept = record.after.record.fields;
    return Object.keys(prev.after.record.fields).some((field) => !Object.hasOwn(kept, field));
  });
}

/** One suggestion: clear until approved, then filled with the project's colour. */
export function ProposalCard(p: ProposalCardProps) {
  const { proposal, projectId, headRev, romSize, schemas, openRecord, client, nowMs } = p;
  const [phase, setPhase] = useState<Phase>("idle");
  const [acked, setAcked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The last press on a button here came to nothing, and the card says why. */
  const [notDone, setNotDone] = useState(false);
  const isFolded = useContext(ReviewedOnMap) === proposal.id;
  const [wasWaiting] = useState(proposal.status === "pending");

  const parsed = useMemo(() => parseProposalPayload(proposal.patch_json), [proposal.patch_json]);
  const payload = parsed.ok ? parsed.value : null;
  const [, checkAgain] = useExpiry(proposal.status === "pending" ? proposal.expires_at : null);
  const eligibility = evaluateProposal(proposal, headRev, nowMs);
  const [wasEligible] = useState(eligibility.eligible);
  const adjustments = useAdjustmentStore(p.adjustments);
  const decision = useSyncExternalStore(adjustments.subscribe, () =>
    adjustments.decision(proposal.id),
  );
  /** What another card for it is doing. */
  const elsewhere = phase === "idle" ? decision?.kind : undefined;
  const saving = phase === "waiting" || phase === "approving" || elsewhere === "approve";
  const busy = saving || phase === "rejecting" || elsewhere === "reject";
  const isOwn = stagedByPlayer(proposal);
  const saved = phase === "approved" || proposal.status === "committed";
  const open = proposal.status === "pending" && phase !== "approved";
  const recordEdits = useMemo(() => {
    const isOpen = (edit: RecordEdit) => Number(isEditTo(edit, openRecord));
    return [...recordEditsIn(parsed)].sort((a, b) => isOpen(b) - isOpen(a));
  }, [parsed, openRecord]);
  const known = severalRecords(recordEdits) ?? p.subject;
  const suggestion = useSuggestedRecords({
    client,
    projectId,
    proposalId: proposal.id,
    adjustments,
    subject: known,
    rev: proposal.expected_revision,
    suggested: recordEdits,
    schemas,
    open: open && eligibility.eligible,
    asSuggested: proposal.status === "committed",
  });
  const { records, loading, failed, refused, edited, editsToSave } = suggestion;
  /** What took its place, when the person holds on to this one. */
  const newer = heldOver(proposal);
  /** It can also be replaced while it is being saved. */
  const latestNewer = useRef(newer);
  useLayoutEffect(() => {
    latestNewer.current = newer;
  }, [newer]);
  const inBytes = payload?.kind === "byte_patches" ? payload : null;
  const bundle = payload?.kind === "bundle" ? payload : null;
  const description = inBytes?.description ?? null;
  const people = peopleIn(records);
  const named = (records.length > 1 ? undefined : p.subject) ?? nameOf(people);
  const unnamed = payload ? SUBJECTS[payload.kind] : "this game";
  const subject = named ?? unnamed;
  const words = bundle?.words ?? description?.whatChanges;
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
    !isFolded &&
    eligibility.eligible &&
    outside === null &&
    open &&
    !loading &&
    refused === null &&
    (records.length === 0 || changes > 0) &&
    (!(edited || newer !== null) || editsToSave.length > 0) &&
    (payload?.kind !== "replace_rom" || acked);

  const { onUnsavedChange } = p;
  const unsaved = open && eligibility.eligible && suggestion.halfTyped;
  useEffect(() => {
    onUnsavedChange?.(proposal.id, unsaved, subject);
    return () => onUnsavedChange?.(proposal.id, false, subject);
  }, [onUnsavedChange, proposal.id, unsaved, subject]);
  const { onInUse } = p;
  const inUse = open && (edited || suggestion.halfTyped || busy || notDone);
  useEffect(() => {
    onInUse?.(proposal.id, inUse);
    return () => onInUse?.(proposal.id, false);
  }, [onInUse, proposal.id, inUse]);

  const target = { project_id: projectId, proposal_id: proposal.id };
  /** The runtime only commits what it staged, so an edited suggestion is staged as its own. */
  const approve = async (client: StudioClient, decision: Decision) => {
    if (!edited && latestNewer.current === null)
      return client.invokeCommand("changes_commit", target);
    const several = records.length > 1;
    const staged = await stageEdits(client, projectId, headRev, editsToSave, several, proposal.id);
    const answer = await commitEdit(client, projectId, staged);
    suggestion.onSaved();
    decision.saved();
    // The edit is already saved; a leftover original only shows as out of date.
    const settleNewer = latestNewer.current;
    const settled =
      settleNewer !== null
        ? settleNewer
          ? reject(client, `${OLDER_APPROVED}${proposal.id}`, settleNewer)
          : Promise.resolve()
        : reject(client, APPROVED_WITH_EDITS);
    await settled.catch(() => {});
    return answer;
  };
  const reject = (client: StudioClient, reason: string, proposal_id = proposal.id) =>
    client.invokeCommand("changes_reject", { ...target, proposal_id, reason });

  /** Set from the press until something is sent. */
  const pressed = useRef<Decision | null>(null);
  /** The preview and replacement state last checked by `onBeforeApprove`. */
  const checked = useRef<{
    readonly after: readonly PreviewRecord[];
    readonly newerAtClick: string | null;
  } | null>(null);
  const closed = useRef(false);
  /** Read by a press that asked first, as the answer can come later. */
  const isBlocked = isFolded || Boolean(p.choice);
  const blocked = useRef(isBlocked);
  useLayoutEffect(() => {
    blocked.current = isBlocked;
  }, [isBlocked]);
  useEffect(() => {
    closed.current = false;
    return () => {
      closed.current = true;
      pressed.current?.end();
    };
  }, []);
  const run = async (client: StudioClient, decision: Decision) => {
    const accept = decision.kind === "approve";
    decidedHere.current = true;
    setError(null);
    setNotDone(false);
    setPhase(accept ? "approving" : "rejecting");
    try {
      if (accept) {
        const rev = revisionOf(await approve(client, decision), headRev + 1);
        approvedHere.current = true;
        setPhase("approved");
        await p.onCommitted?.(rev);
      } else {
        // The runtime has closed one that was replaced, so only this app still has to let go of it.
        if (latestNewer.current === null) await reject(client, "Rejected by user");
        else decision.saved();
        setPhase("idle");
        await p.onRejected?.(proposal.id);
      }
    } catch (err) {
      setPhase("idle");
      setNotDone(true);
      // The card itself says when it has expired.
      if (accept && evaluateProposal(proposal, headRev, nowMs).reason === "expired") checkAgain();
      else setError(whyNotSaved(err));
    } finally {
      // By now the project was read again, so no card offers what was decided.
      decision.end();
    }
  };
  const startRejecting = (client: StudioClient) => {
    const decision = adjustments.decide(proposal.id, "reject");
    if (decision) void run(client, decision);
  };

  /** `asked` is true when it was pressed a while ago, and a question was answered since. */
  const startApproving = (
    asked: boolean,
    newerAtClick: string | null,
    after: readonly PreviewRecord[],
  ) => {
    // Nothing would unlock it, as this card has already let go.
    if (closed.current || blocked.current) return;
    setError(null);
    // It can have expired since the card was drawn, as after the computer slept.
    if (!evaluateProposal(proposal, headRev, nowMs).eligible) {
      checkAgain();
      // The pressed button is about to be turned off.
      card.current?.focus({ preventScroll: true });
      return;
    }
    // A second press can come before this one is drawn, or after it was saved.
    if (approvedHere.current) return;
    // Never reject an unseen newer suggestion that arrived behind a confirmation dialog.
    if (latestNewer.current !== newerAtClick) {
      if (asked)
        setError(
          latestNewer.current
            ? "Nothing was saved, because a newer suggestion arrived. Check it, then try again."
            : "Nothing was saved, because the newer suggestion changed. Check it, then try again.",
        );
      setNotDone(asked);
      return;
    }
    // Nor is a newer value from another card saved before this one shows it.
    if (adjustments.get(proposal.id) !== suggestion.changes) {
      if (asked) setError("Nothing was saved, because a value changed. Check it, then try again.");
      setNotDone(asked);
      return;
    }
    const decision = adjustments.decide(proposal.id, "approve");
    if (!decision) return;
    checked.current = { after, newerAtClick };
    pressed.current = decision;
    decidedHere.current = true;
    setPhase("waiting");
  };
  // Waits for After, as only what it shows is saved. If previewing failed, every edit is.
  useEffect(() => {
    if (phase !== "waiting" || suggestion.updating) return;
    const decision = pressed.current;
    if (canSave && client && decision) {
      pressed.current = null;
      const after = records.map(({ preview }) => preview);
      const before = checked.current;
      if (p.onBeforeApprove && before && mayLoseMore(before.after, after)) {
        let asked = false;
        let ran = false;
        p.onBeforeApprove(() => {
          ran = true;
          if (!asked) void run(client, decision);
          else startApproving(true, before.newerAtClick, after);
        }, after);
        asked = true;
        if (!ran) {
          decision.end();
          setPhase("idle");
        }
        return;
      }
      void run(client, decision);
    } else {
      decision?.end();
      setPhase("idle");
    }
  });

  // The pressed button goes away or is turned off, which would drop focus out of the card.
  const card = useRef<HTMLElement>(null);
  const decidedHere = useRef(false);
  const approvedHere = useRef(false);
  useEffect(() => {
    if (!busy && decidedHere.current) keepFocus(card);
  }, [busy]);
  const { focusAfter } = p;
  const tookFocus = useRef(false);
  // Only a layout effect still finds the card, and its focus, on the page.
  useLayoutEffect(
    () => () => {
      tookFocus.current = card.current?.contains(document.activeElement) ?? false;
    },
    [],
  );
  useEffect(
    () => () => {
      if (decidedHere.current || tookFocus.current) keepFocus(focusAfter);
    },
    [focusAfter],
  );

  const word = saved
    ? isOwn
      ? "Saved"
      : "Approved"
    : saving
      ? "Saving"
      : eligibility.eligible
        ? isOwn
          ? "Not saved yet"
          : "Suggested"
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
  const onMap = people.find(({ place }) => place)?.place?.map.id;
  const steps = people.length > 1 ? p.steps : undefined;
  const at = p.steps && !loading ? personAt(people, p.steps) : undefined;
  /** Whoever is shown isn't on the open map, as when a newer suggestion is about someone else. */
  const isElsewhere = at && at.mapIds.length > 0 && !at.mapIds.includes(p.steps?.mapId ?? "");
  const only = steps && at;
  useEffect(() => {
    if (at && at.key !== p.steps?.person) p.steps?.onStart(at.key);
  });
  const { onShowOnMap } = p;
  const canShow = open && eligibility.eligible;
  const pointing = usePointedCard(card, proposal.id, isFolded);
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

  const article = (
    <article
      ref={card}
      data-proposal={proposal.id}
      {...pointing}
      // Half-typed text stays in it.
      hidden={isFolded}
      tabIndex={-1}
      className="crt-proposal-card"
      aria-label={
        inBytes || bundle
          ? `${bundle && isOwn ? "Your suggestion" : "Suggestion"}: ${title}`
          : `${isOwn ? "Your change to" : "Suggestion for"} ${subject}`
      }
      // Turned down, it lifts away. Approved, it goes into the game below it.
      data-leave={saved ? "sink" : "lift"}
      data-out-of-date={outOfDate || undefined}
      data-just-outdated={(outOfDate && wasEligible) || undefined}
      data-just-saved={(saved && wasWaiting) || undefined}
    >
      <div className="crt-inspector-bar">
        {p.lead}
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
        <>
          {steps && <SuggestedPeople people={people} at={only} onStep={steps.onStep} />}
          <SuggestedRecordList
            suggestion={suggestion}
            people={people}
            only={only}
            locked={!open || busy || !eligibility.eligible}
            waiting={busy}
            saved={saved}
            outdated={outOfDate && eligibility.reason === "stale"}
            onOpenRecord={p.onOpenRecord}
            above={
              onShowOnMap &&
              client &&
              ((shown) => (
                <SuggestedMaps
                  suggestion={suggestion}
                  client={client}
                  people={people}
                  shown={shown}
                  onShow={canShow ? onShowOnMap : undefined}
                />
              ))
            }
          />
        </>
      )}
      {payload && payload.kind !== "record_edits" && payload.kind !== "byte_patches" && !bundle && (
        <p className="crt-proposal-summary">{summarize(payload, p.checkpoints)}</p>
      )}
      {bundle && (
        <>
          {!isOwn && (
            <p className="crt-proposal-summary">
              These are the agent's words. Cartridge can't check them.
            </p>
          )}
          <ShowBytes>
            <ByteChange {...made} patches={bundle.patches} onOpenBytes={p.onOpenBytes} />
          </ShowBytes>
        </>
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
        {newer && open && !busy && !p.choice && (
          <SlimAlert tone="info" title="A newer suggestion is ready.">
            Approving this one rejects it.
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
          {onShowOnMap && onMap !== undefined && canShow && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onKeyDown={ignoreHeld}
              onClick={() => onShowOnMap(onMap)}
            >
              Show on map
            </Button>
          )}
          {!steps && at && isElsewhere && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onKeyDown={ignoreHeld}
              onClick={() => {
                // The pressed button goes away.
                card.current?.focus({ preventScroll: true });
                p.steps?.onStep(at);
              }}
            >
              Show on map
            </Button>
          )}
          {p.links}
        </div>
        {open && p.choice}
        {open && !p.choice && (
          <div className="crt-proposal-actions">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="crt-reject-btn"
              disabled={!client || busy || isFolded}
              loading={phase === "rejecting" || elsewhere === "reject"}
              onClick={() => client && startRejecting(client)}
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
              onKeyDown={ignoreHeld}
              loading={saving}
              onClick={() => {
                let asked = false;
                const newerAtClick = latestNewer.current;
                const after = records.map(({ preview }) => preview);
                if (p.onBeforeApprove)
                  p.onBeforeApprove(() => startApproving(asked, newerAtClick, after), after);
                else startApproving(asked, newerAtClick, after);
                asked = true;
              }}
            >
              {approveWords(people, edited)}
            </Button>
          </div>
        )}
      </div>
    </article>
  );
  return (
    <>
      {isFolded && <p className="crt-proposal-away">Reviewing on the map</p>}
      {article}
    </>
  );
}
