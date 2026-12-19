import { useEffect, useMemo, useState } from "react";
import { ProposalReviewBar } from "../approvals/ProposalReviewBar";
import { parseProposalPayload } from "../approvals/model";
import { type EntityRecord, parseEntityGetResponse } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import type { SchemeId } from "../ui/schemes";

export interface ChatProposalCardProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly proposal: ProposalSummary;
  readonly proposals: readonly ProposalSummary[];
  readonly schemas: readonly EntitySchema[];
  readonly scheme?: SchemeId;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeApprove?: (run: () => void) => void;
}

/** Inline proposal card that loads entity record context at expected_revision before diffing. */
export function ChatProposalCard({
  client,
  projectId,
  headRev,
  proposal,
  proposals,
  schemas,
  scheme,
  onCommitted,
  onBeforeApprove,
}: ChatProposalCardProps) {
  const parsed = useMemo(() => parseProposalPayload(proposal.patch_json), [proposal.patch_json]);
  const ep = parsed.ok && parsed.value.kind === "entity_fields" ? parsed.value : null;
  const schema = ep ? schemas.find((s) => s.id === ep.schemaId) : undefined;
  const [record, setRecord] = useState<EntityRecord | undefined>();

  useEffect(() => {
    if (!ep) return;
    let active = true;
    void client
      .invokeCommand("entity_get", {
        project_id: projectId,
        schema_id: ep.schemaId,
        entity_id: ep.entityId,
        rev: proposal.expected_revision,
      })
      .then((raw) => {
        const res = parseEntityGetResponse(raw);
        if (active && res.ok) setRecord(res.value.record);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [client, ep, projectId, proposal.expected_revision]);

  return (
    <ProposalReviewBar
      proposalId={proposal.id}
      projectId={projectId}
      headRev={headRev}
      proposals={proposals}
      schema={schema}
      record={record}
      client={client}
      scheme={scheme}
      onCommitted={onCommitted}
      onBeforeApprove={onBeforeApprove}
      onRejected={() => onCommitted?.(headRev)}
    />
  );
}
