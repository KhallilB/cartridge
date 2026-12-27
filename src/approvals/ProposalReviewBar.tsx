import {
  type ReactNode,
  useCallback,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { EntityRecord } from "../inspector/model";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { useMakeRoom } from "../ui/useMakeRoom";
import { ProposalCard, type ProposalCardProps } from "./ProposalCard";
import { useAdjustmentStore } from "./adjustments";
import { isEditTo, parseProposalPayload, recordEditsIn } from "./model";

type CardProps = Omit<
  ProposalCardProps,
  "proposal" | "links" | "schemas" | "openRecord" | "onBeforeApprove" | "onInUse"
>;

export interface ProposalReviewBarProps extends CardProps {
  /** The open record and its kind. */
  readonly schema?: EntitySchema;
  readonly record?: EntityRecord;
  /** Every kind, to label a suggestion's other records. */
  readonly schemas?: readonly EntitySchema[];
  readonly proposals: readonly ProposalSummary[];
  readonly onBeforeApprove?: (
    proposalId: string,
    ...asks: Parameters<NonNullable<ProposalCardProps["onBeforeApprove"]>>
  ) => void;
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

/**
 * Suggestions still waiting for the open record; the chat holds the project-wide ones. One made for
 * another version can't be approved, so it only stays while the person's edits or answer are in it.
 */
export function ProposalReviewBar(props: ProposalReviewBarProps) {
  const { proposals, schema, record, schemas, onBeforeApprove, ...card } = props;
  const known = useMemo(() => schemas ?? (schema && [schema]), [schemas, schema]);
  const adjustments = useAdjustmentStore(props.adjustments);
  // As text, so that typing in a suggestion doesn't draw all of them again.
  const adjusted = useSyncExternalStore(adjustments.subscribe, () =>
    JSON.stringify(proposals.flatMap(({ id }) => (adjustments.all().has(id) ? [id] : []))),
  );
  const isAdjusted = useMemo(() => new Set<string>(JSON.parse(adjusted)), [adjusted]);
  const [inUse, setInUse] = useState<ReadonlySet<string>>(new Set());
  const onInUse = useCallback((id: string, isInUse: boolean) => {
    setInUse((all) => {
      if (all.has(id) === isInUse) return all;
      const others = [...all].filter((other) => other !== id);
      return new Set(isInUse ? [...others, id] : others);
    });
  }, []);
  const visible = proposals.filter(
    (p) =>
      p.status === "pending" &&
      (p.expected_revision === props.headRev || inUse.has(p.id) || isAdjusted.has(p.id)) &&
      editsOf(p.patch_json).some((edit) => isEditTo(edit, record)),
  );
  if (!record || visible.length === 0) return null;
  return (
    <Waiting>
      {visible.map((proposal) => (
        <ProposalCard
          key={proposal.id}
          {...card}
          adjustments={adjustments}
          proposal={proposal}
          schemas={known}
          openRecord={record}
          onInUse={onInUse}
          onBeforeApprove={onBeforeApprove && ((...asks) => onBeforeApprove(proposal.id, ...asks))}
        />
      ))}
    </Waiting>
  );
}
