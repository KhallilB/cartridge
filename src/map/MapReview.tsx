import { Button } from "@kb.ui/react";
import {
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { ProposalCard, type ProposalCardProps } from "../approvals/ProposalCard";
import type { AdjustmentStore } from "../approvals/adjustments";
import { evaluateProposal, heldOver } from "../approvals/model";
import { ReviewedOnMap } from "../approvals/reviewedOnMap";
import { useExpiry } from "../approvals/useExpiry";
import type { ProposalSummary } from "../ipc/types";
import { SlimAlert } from "../ui/SlimAlert";
import { ignoreHeld } from "../ui/ignoreHeld";
import { type MapSuggestion, suggestedInWords } from "./useMapSuggestions";

/** Why a review can't go on, or null while it can. */
function whyEnded(proposal: ProposalSummary | undefined, headRev: number): string | null {
  if (!proposal) return "The suggestion is gone.";
  const { eligible, reason, label } = evaluateProposal(proposal, headRev);
  if (eligible || reason === "invalid") return null;
  if (reason !== "consumed") return `${label}.`;
  return `The suggestion was ${proposal.status === "committed" ? "approved" : proposal.status}.`;
}

interface ChoiceProps {
  /** False once it can only be read. */
  readonly canKeep: boolean;
  readonly onKeep: () => void;
  readonly onTake: () => void;
}

/** Asks which of the two to go on with, as only the older one has the person's changes. */
function Choice({ canKeep, onKeep, onTake }: ChoiceProps) {
  const take = useRef<HTMLButtonElement>(null);
  // It takes the place of Approve, which can have had the focus.
  useLayoutEffect(() => {
    if (document.activeElement === document.body) take.current?.focus({ preventScroll: true });
  }, []);
  return (
    <>
      <SlimAlert tone="info" title="A newer suggestion is ready.">
        {canKeep
          ? "It doesn't have your latest changes. Choose which to keep."
          : "It doesn't have your latest changes, but this one can't be approved any more."}
      </SlimAlert>
      <div className="crt-proposal-actions">
        {canKeep && (
          <Button size="sm" variant="secondary" onKeyDown={ignoreHeld} onClick={onKeep}>
            Keep this one
          </Button>
        )}
        <Button ref={take} size="sm" variant="secondary" onKeyDown={ignoreHeld} onClick={onTake}>
          Take the newer one
        </Button>
      </div>
    </>
  );
}

export interface MapReviewProps
  extends Omit<ProposalCardProps, "proposal" | "adjustments" | "choice"> {
  /** Undefined once the project no longer has it. */
  readonly proposal: ProposalSummary | undefined;
  readonly adjustments: AdjustmentStore;
  readonly closeRef: RefObject<HTMLButtonElement | null>;
  /** When it was opened somewhere else than on the map. */
  readonly takesFocus: boolean;
  /** Whether whoever is picked has changes of yours that wait behind it. */
  readonly setsAside: () => boolean;
  /** It took the place of the one that was open here. */
  readonly isNewer: boolean;
  readonly onTakeNewer: (id: string) => void;
  /** With the reason when it ended by itself, and null when it was the person's own doing. */
  readonly onClose: (why: string | null) => void;
}

/** A suggestion in the editor's place, which is the only one with its buttons while it is here. */
export function MapReview(props: MapReviewProps) {
  const { proposal, closeRef, takesFocus, isNewer, onTakeNewer, onClose, setsAside, ...card } =
    props;
  // Nothing here changes them.
  const [hasOwn] = useState(setsAside);
  const { adjustments, headRev, onCommitted, onRejected } = card;
  useExpiry(proposal?.status === "pending" ? proposal.expires_at : null);
  const id = proposal?.id ?? "";
  // The card still says what comes of a press until it is over.
  const isDeciding = useSyncExternalStore(
    adjustments.subscribe,
    () => adjustments.decision(id) !== undefined,
  );
  const wasDecidedHere = useRef(false);
  const held = useSyncExternalStore(adjustments.subscribe, adjustments.held).get(id);
  const newer = proposal && heldOver(proposal);
  const mustChoose = Boolean(newer) && held?.isChosen === false && !isDeciding;
  const why = mustChoose ? null : whyEnded(proposal, headRev);
  // Before the project goes on with a newer one, which nobody asked for after an answer here.
  useLayoutEffect(() => {
    const isOver = why !== null || wasDecidedHere.current;
    if (isOver && !isDeciding) onClose(wasDecidedHere.current ? null : why);
  });
  // The one before it can have had the focus.
  useLayoutEffect(() => {
    if (isNewer && document.activeElement === document.body)
      closeRef.current?.focus({ preventScroll: true });
  }, [isNewer, closeRef]);
  const takesFocusAtFirst = useRef(takesFocus);
  useEffect(() => {
    if (!takesFocusAtFirst.current) return;
    // The panel that opens takes the focus first.
    const later = setTimeout(() => closeRef.current?.focus());
    return () => clearTimeout(later);
  }, [closeRef]);
  const close = (
    <Button
      ref={closeRef}
      size="sm"
      variant="ghost"
      onKeyDown={ignoreHeld}
      onClick={() => onClose(null)}
    >
      ‹ Close review
    </Button>
  );
  const choice = mustChoose && newer && proposal && (
    <Choice
      canKeep={evaluateProposal(proposal, headRev).eligible}
      onKeep={() => {
        adjustments.hold(id, { newer, isChosen: true });
        // The pressed button goes away.
        closeRef.current?.focus();
      }}
      onTake={() => {
        adjustments.forget(id);
        onTakeNewer(newer);
      }}
    />
  );
  return (
    <section className="crt-map-review" aria-label="Review">
      {!proposal && close}
      {isNewer && !newer && (
        <SlimAlert tone="info" title="This is a newer suggestion.">
          It replaced the one you were looking at.
        </SlimAlert>
      )}
      {hasOwn && (
        <p className="crt-proposal-away">
          Your changes are set aside. They come back when this closes.
        </p>
      )}
      {proposal && (
        <ReviewedOnMap.Provider value={null}>
          <ProposalCard
            {...card}
            key={id}
            proposal={proposal}
            lead={close}
            choice={choice || undefined}
            onCommitted={(rev) => {
              wasDecidedHere.current = true;
              return onCommitted?.(rev);
            }}
            onRejected={(id) => {
              wasDecidedHere.current = true;
              return onRejected?.(id);
            }}
          />
        </ReviewedOnMap.Provider>
      )}
    </section>
  );
}

export interface WaitingForProps {
  /** Those for whoever is picked. */
  readonly suggested: readonly MapSuggestion[];
  readonly onReview: (suggestion: MapSuggestion) => void;
}

/** Says that someone who is shown as they are has a suggestion too, and leads to it. */
export const WaitingFor = ({ suggested, onReview }: WaitingForProps) =>
  suggested.map((each) => (
    <div key={each.proposalId} className="crt-map-waiting">
      <p>A suggestion is waiting. {suggestedInWords(each)}.</p>
      {each.isTheirs && (
        <Button size="sm" variant="secondary" onKeyDown={ignoreHeld} onClick={() => onReview(each)}>
          Review it
        </Button>
      )}
    </div>
  ));
