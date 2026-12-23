import { useMemo } from "react";
import type { EntityRecord } from "../inspector/model";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ProposalCard, type ProposalCardProps } from "./ProposalCard";
import { isEditTo, parseProposalPayload, recordEditsIn } from "./model";
import { useEditedRecords } from "./useEditedRecords";

type CardProps = Omit<ProposalCardProps, "proposal" | "links" | "schemas" | "records">;

export interface ProposalReviewBarProps extends CardProps {
  /** The open record and its kind. */
  readonly schema?: EntitySchema;
  readonly record?: EntityRecord;
  /** Every kind, to label a suggestion's other records. */
  readonly schemas?: readonly EntitySchema[];
  readonly proposals: readonly ProposalSummary[];
}

const editsOf = (patchJson: string) => recordEditsIn(parseProposalPayload(patchJson));

interface OpenRecordCardProps extends ProposalCardProps {
  readonly record: EntityRecord;
}

/** The open record is already here, so this reads only the others. */
function OpenRecordCard({ record, ...card }: OpenRecordCardProps) {
  const { client, projectId, proposal } = card;
  const others = useMemo(
    () => editsOf(proposal.patch_json).filter((edit) => !isEditTo(edit, record)),
    [proposal.patch_json, record],
  );
  const read = useEditedRecords(client, projectId, proposal.expected_revision, others);
  return <ProposalCard {...card} records={[record, ...read]} />;
}

/** Suggestions still waiting for the open record; the chat holds the project-wide ones. */
export function ProposalReviewBar(props: ProposalReviewBarProps) {
  const { proposals, schema, record, schemas = schema && [schema], ...card } = props;
  const visible = proposals.filter(
    (p) => p.status === "pending" && editsOf(p.patch_json).some((edit) => isEditTo(edit, record)),
  );
  if (!record || visible.length === 0) return null;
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
        <OpenRecordCard
          key={proposal.id}
          {...card}
          proposal={proposal}
          schemas={schemas}
          record={record}
        />
      ))}
    </section>
  );
}
