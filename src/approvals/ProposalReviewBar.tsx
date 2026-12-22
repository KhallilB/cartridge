import type { ProposalSummary } from "../ipc/types";
import { ProposalCard, type ProposalCardProps } from "./ProposalCard";
import { parseProposalPayload } from "./model";

export interface ProposalReviewBarProps extends Omit<ProposalCardProps, "proposal" | "links"> {
  readonly proposals: readonly ProposalSummary[];
}

/** Suggestions still waiting for the open record; the chat holds the project-wide ones. */
export function ProposalReviewBar({ proposals, ...card }: ProposalReviewBarProps) {
  const { schema, record } = card;
  const visible = proposals.filter((p) => {
    if (p.status !== "pending") return false;
    const parsed = parseProposalPayload(p.patch_json);
    if (!parsed.ok || parsed.value.kind !== "entity_fields") return false;
    const { schemaId, entityId } = parsed.value;
    return schemaId === schema?.id && entityId === record?.id;
  });
  if (visible.length === 0) return null;
  return (
    <section
      className="crt-proposal-list"
      aria-label="Waiting for you"
      onKeyDown={(e) => {
        // The record's form is around this, and Enter in a number box would save its draft.
        if (e.key === "Enter" && e.target instanceof HTMLInputElement) e.preventDefault();
      }}
    >
      {visible.map((proposal) => (
        <ProposalCard key={proposal.id} {...card} proposal={proposal} />
      ))}
    </section>
  );
}
