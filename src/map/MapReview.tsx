import { Button } from "@kb.ui/react";
import { type RefObject, useEffect, useRef, useSyncExternalStore } from "react";
import { ProposalCard, type ProposalCardProps } from "../approvals/ProposalCard";
import type { AdjustmentStore } from "../approvals/adjustments";
import { evaluateProposal } from "../approvals/model";
import { ReviewedOnMap } from "../approvals/reviewedOnMap";
import { useExpiry } from "../approvals/useExpiry";
import type { ProposalSummary } from "../ipc/types";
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

export interface MapReviewProps extends Omit<ProposalCardProps, "proposal" | "adjustments"> {
  /** Undefined once the project no longer has it. */
  readonly proposal: ProposalSummary | undefined;
  readonly adjustments: AdjustmentStore;
  readonly closeRef: RefObject<HTMLButtonElement | null>;
  /** When it was opened somewhere else than on the map. */
  readonly takesFocus: boolean;
  /** With the reason when it ended by itself, and null when it was the person's own doing. */
  readonly onClose: (why: string | null) => void;
}

/** A suggestion in the editor's place, which is the only one with its buttons while it is here. */
export function MapReview({ proposal, closeRef, takesFocus, onClose, ...card }: MapReviewProps) {
  const { adjustments, headRev, onCommitted, onRejected } = card;
  useExpiry(proposal?.status === "pending" ? proposal.expires_at : null);
  const id = proposal?.id ?? "";
  // The card still says what comes of a press until it is over.
  const isDeciding = useSyncExternalStore(
    adjustments.subscribe,
    () => adjustments.decision(id) !== undefined,
  );
  const wasDecidedHere = useRef(false);
  const why = whyEnded(proposal, headRev);
  useEffect(() => {
    if (why !== null && !isDeciding) onClose(wasDecidedHere.current ? null : why);
  });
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
  return (
    <section className="crt-map-review" aria-label="Review">
      {!proposal && close}
      {proposal && (
        <ReviewedOnMap.Provider value={null}>
          <ProposalCard
            {...card}
            key={id}
            proposal={proposal}
            lead={close}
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
  readonly onReview: (proposalId: string) => void;
}

/** Says that someone who is shown as they are has a suggestion too, and leads to it. */
export const WaitingFor = ({ suggested, onReview }: WaitingForProps) =>
  suggested.map((each) => (
    <div key={each.proposalId} className="crt-map-waiting">
      <p>A suggestion is waiting. {suggestedInWords(each)}.</p>
      {each.isTheirs && (
        <Button
          size="sm"
          variant="secondary"
          onKeyDown={ignoreHeld}
          onClick={() => onReview(each.proposalId)}
        >
          Review it
        </Button>
      )}
    </div>
  ));
