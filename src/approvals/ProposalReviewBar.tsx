import { type ReactNode, useMemo, useRef } from "react";
import type { EntityRecord } from "../inspector/model";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { useMakeRoom } from "../ui/useMakeRoom";
import { ProposalCard, type ProposalCardProps } from "./ProposalCard";
import { isEditTo, parseProposalPayload, recordEditsIn } from "./model";

type CardProps = Omit<
  ProposalCardProps,
  "proposal" | "links" | "schemas" | "openRecord" | "onBeforeApprove"
>;

export interface ProposalReviewBarProps extends CardProps {
  /** The open record and its kind. */
  readonly schema?: EntitySchema;
  readonly record?: EntityRecord;
  /** Every kind, to label a suggestion's other records. */
  readonly schemas?: readonly EntitySchema[];
  readonly proposals: readonly ProposalSummary[];
  readonly onBeforeApprove?: (proposalId: string, run: () => void) => void;
}

const editsOf = (patchJson: string) => recordEditsIn(parseProposalPayload(patchJson));

function Waiting({ children }: { readonly children: ReactNode }) {
  const list = useRef<HTMLElement>(null);
  useMakeRoom(list);
  return (
    <section
      ref={list}
      className="crt-proposal-list"
      aria-label="Waiting for you"
      onKeyDown={(e) => {
        // The record's form is around this, and Enter in a number box would save its draft.
        if (e.key === "Enter" && e.target instanceof HTMLInputElement) e.preventDefault();
      }}
    >
      {children}
    </section>
  );
}

/** Suggestions still waiting for the open record; the chat holds the project-wide ones. */
export function ProposalReviewBar(props: ProposalReviewBarProps) {
  const { proposals, schema, record, schemas, onBeforeApprove, ...card } = props;
  const known = useMemo(() => schemas ?? (schema && [schema]), [schemas, schema]);
  const visible = proposals.filter(
    (p) => p.status === "pending" && editsOf(p.patch_json).some((edit) => isEditTo(edit, record)),
  );
  if (!record || visible.length === 0) return null;
  return (
    <Waiting>
      {visible.map((proposal) => (
        <ProposalCard
          key={proposal.id}
          {...card}
          proposal={proposal}
          schemas={known}
          openRecord={record}
          onBeforeApprove={onBeforeApprove && ((run) => onBeforeApprove(proposal.id, run))}
        />
      ))}
    </Waiting>
  );
}
