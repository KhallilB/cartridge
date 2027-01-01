import { Chat, type Check } from "@kb.ui/chat";
import { Button } from "@kb.ui/react";
import { type RefObject, useRef, useState } from "react";
import { ProposalCard } from "../approvals/ProposalCard";
import { type AdjustmentStore, useAdjustmentStore } from "../approvals/adjustments";
import { isOutside, placesIn } from "../approvals/bytePlaces";
import {
  OLDER_APPROVED,
  type RecordEdit,
  firstPatchOffset,
  parseProposalPayload,
  patchesToShow,
  stagedByPlayer,
  wasHeld,
  wasReplaced,
} from "../approvals/model";
import { nameOf, peopleIn } from "../approvals/people";
import { useSuggestionWords } from "../approvals/suggestionWords";
import { useSuggestedRecords } from "../approvals/useSuggestedRecords";
import { APPROVED_WITH_EDITS } from "../approvals/versionActions";
import type { EditGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import type { RecordRef } from "../outcome/model";
import type { EntitySelection } from "../state/studioStore";
import { useMakeRoom } from "../ui/useMakeRoom";

/** Jumps from the chat into the drawer. */
export interface ChatLinks {
  readonly openEntity: (selection: EntitySelection) => void;
  readonly openBytes: (offset: number) => void;
  readonly openChanges: (fromRev: number, toRev: number) => void;
  /** Shows a record where it is, without picking it. Missing where maps can't be shown. */
  readonly openOnMap?: ((mapId: string, record: RecordRef) => void) | undefined;
  /** Reviews a suggestion on a map. Missing as above. */
  readonly showOnMap?: ((proposalId: string, mapId: string) => void) | undefined;
}

export interface ChatProposalCardProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly loadedRev?: number | null;
  /** Undefined when the game's size isn't known. */
  readonly romSize: number | undefined;
  readonly proposal: ProposalSummary;
  /** Every suggestion, to know the one that replaced this. */
  readonly proposals?: readonly ProposalSummary[];
  readonly schemas: readonly EntitySchema[];
  readonly checkpoints?: readonly CheckpointRecord[];
  readonly links?: ChatLinks;
  readonly adjustments?: AdjustmentStore;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeCommit?: EditGuard["onBeforeCommit"];
  readonly onUnsavedChange?: EditGuard["onUnsavedChange"];
}

const NO_EDITS: readonly RecordEdit[] = [];

function emulatorChecks(
  loadedRev: number | null | undefined,
): readonly Check<number>[] | undefined {
  if (loadedRev === undefined) return undefined;
  const known = typeof loadedRev === "number" && Number.isFinite(loadedRev);
  return [
    {
      id: "emulator-loaded",
      name: "Emulator",
      source: "emulator",
      outcome: known ? "passed" : "unknown",
      coveredRevision: known ? loadedRev : null,
      checkedAt: "",
    },
  ];
}

function reviewRevisions(
  baseRev: number,
  headRev: number,
  loadedRev: number | null | undefined,
): readonly number[] | undefined {
  if (typeof loadedRev !== "number" || !Number.isFinite(loadedRev)) return undefined;
  return [...new Set([baseRev, loadedRev, headRev])].sort((a, b) => a - b);
}

/** A suggestion that was turned down or replaced. */
function ClosedSuggestion(
  p: ChatProposalCardProps & { readonly line: RefObject<HTMLParagraphElement | null> },
) {
  const { client, projectId, proposal, schemas, line } = p;
  const { status, reject_reason } = proposal;
  const { edits, words, ...one } = useSuggestionWords(client, projectId, proposal, schemas);
  const { records } = useSuggestedRecords({
    ...{ client, projectId, schemas, proposalId: proposal.id, rev: proposal.expected_revision },
    adjustments: useAdjustmentStore(p.adjustments),
    subject: undefined,
    // One record is read by its name alone.
    suggested: edits.length > 1 ? edits : NO_EDITS,
    open: false,
    asSuggested: true,
  });
  const subject = nameOf(peopleIn(records)) ?? one.subject;
  const isApproved = reject_reason === APPROVED_WITH_EDITS || wasHeld(proposal, p.proposals);
  if (wasReplaced(proposal, p.proposals) && !isApproved)
    return (
      <p ref={line} tabIndex={-1} className="crt-chat-aside">
        Replaced by a newer suggestion
      </p>
    );
  if (stagedByPlayer(proposal))
    return (
      <p ref={line} tabIndex={-1} className="crt-chat-aside">
        Not saved{words ? `: ${words}` : subject && `: your change to ${subject}`}
      </p>
    );
  if (words)
    return (
      <p ref={line} tabIndex={-1} className="crt-chat-aside">
        Suggestion {status}: <bdi>{words}</bdi>
      </p>
    );
  return (
    <p ref={line} tabIndex={-1} className="crt-chat-aside">
      Suggestion{subject ? ` for ${subject}` : ""}{" "}
      {isApproved
        ? "approved with your edits"
        : reject_reason?.startsWith(OLDER_APPROVED)
          ? "not used, as you kept the older one"
          : status}
    </p>
  );
}

/** A suggestion in the conversation. Turned down, its card lifts away from the line it becomes. */
export function ChatProposalCard(props: ChatProposalCardProps) {
  const place = useRef<HTMLDivElement>(null);
  useMakeRoom(place);
  /** The card, or the line it became by the time it is asked for. */
  const [now] = useState(() => ({
    get current() {
      return place.current?.querySelector<HTMLElement>("[tabindex='-1']") ?? null;
    },
  }));
  return (
    <div ref={place} className="crt-chat-suggestion">
      <Suggestion {...props} afterSave={now} />
    </div>
  );
}

/** Read against the version it was made for. */
function Suggestion(
  props: ChatProposalCardProps & { readonly afterSave: RefObject<HTMLElement | null> },
) {
  const { proposal, headRev, loadedRev, links, onCommitted, onBeforeCommit, afterSave, ...card } =
    props;
  const { status, patch_json, expected_revision: madeFor } = proposal;
  const line = useRef<HTMLParagraphElement>(null);
  if (status !== "pending" && status !== "committed")
    return <ClosedSuggestion {...props} line={line} />;

  const parsed = parseProposalPayload(patch_json);
  // A suggestion that isn't for a record keeps its addresses behind "Show bytes".
  const isBundle = parsed.ok && parsed.value.kind === "bundle";
  const folded = isBundle || (parsed.ok && parsed.value.kind === "byte_patches");
  const bytes = patchesToShow(parsed, card.schemas);
  const [place, ...others] = bytes ? placesIn(bytes) : [];
  // Each address on the card opens its own place, so this is only for a single one.
  const single = !folded && place && others.length === 0 && !isOutside(place, card.romSize);
  const offset = isBundle
    ? null
    : !bytes
      ? firstPatchOffset(patch_json)
      : single
        ? place.offset
        : null;
  const committed = status === "committed";
  const makesVersion = parsed.ok && parsed.value.kind !== "checkpoint_pin";
  return (
    <Chat.ReviewCard
      title="Suggestion review"
      appName="Cartridge"
      revisionNoun="version"
      baseRevision={madeFor}
      currentRevision={headRev}
      revisions={reviewRevisions(madeFor, headRev, loadedRev)}
      checks={emulatorChecks(loadedRev)}
      receipt={committed ? "applied" : undefined}
      appliedRevision={committed ? (makesVersion ? madeFor + 1 : madeFor) : undefined}
    >
      <ProposalCard
        {...card}
        headRev={headRev}
        proposal={proposal}
        focusAfter={line}
        onOpenRecord={
          links &&
          (({ edit: { schemaId, entityId }, name }) =>
            links.openEntity({ schemaId, entityId, label: name }))
        }
        onOpenBytes={links?.openBytes}
        onShowOnMap={links?.showOnMap && ((mapId) => links.showOnMap?.(proposal.id, mapId))}
        links={
          links &&
          (committed ? makesVersion : offset !== null) && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() =>
                committed ? links.openChanges(madeFor, madeFor + 1) : links.openBytes(offset ?? 0)
              }
            >
              {committed ? "View changes" : "View bytes"}
            </Button>
          )
        }
        onCommitted={onCommitted}
        onBeforeApprove={
          makesVersion && onBeforeCommit
            ? (run, after) => onBeforeCommit(run, proposal.id, afterSave, after)
            : undefined
        }
        onRejected={() => onCommitted?.(headRev)}
      />
    </Chat.ReviewCard>
  );
}
