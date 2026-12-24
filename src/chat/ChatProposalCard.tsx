import { Button } from "@kb.ui/react";
import { useEffect, useMemo, useState } from "react";
import { ProposalCard } from "../approvals/ProposalCard";
import { firstPatchOffset, parseProposalPayload } from "../approvals/model";
import { APPROVED_WITH_EDITS } from "../approvals/versionActions";
import { type EntityRecord, parseEntityGetResponse, recordLabel } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import type { EntitySelection } from "../state/studioStore";
import type { SchemeId } from "../ui/schemes";

/** Jumps from the chat into the drawer. */
export interface ChatLinks {
  readonly openEntity: (selection: EntitySelection) => void;
  readonly openBytes: (offset: number) => void;
  readonly openChanges: (fromRev: number, toRev: number) => void;
}

export interface ChatProposalCardProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly proposal: ProposalSummary;
  readonly schemas: readonly EntitySchema[];
  readonly checkpoints?: readonly CheckpointRecord[];
  readonly scheme?: SchemeId;
  readonly links?: ChatLinks;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeApprove?: (run: () => void) => void;
}

/** A suggestion in the conversation, read against the version it was made for. */
export function ChatProposalCard(props: ChatProposalCardProps) {
  const { client, projectId, headRev, proposal, schemas, links, onCommitted } = props;
  const parsed = useMemo(() => parseProposalPayload(proposal.patch_json), [proposal.patch_json]);
  const target = parsed.ok && parsed.value.kind === "entity_fields" ? parsed.value : null;
  const schema = target ? schemas.find((s) => s.id === target.schemaId) : undefined;
  const [record, setRecord] = useState<EntityRecord | undefined>();
  const madeFor = proposal.expected_revision;

  useEffect(() => {
    if (!target) return;
    let active = true;
    void client
      .invokeCommand("entity_get", {
        project_id: projectId,
        schema_id: target.schemaId,
        entity_id: target.entityId,
        rev: madeFor,
      })
      .then((raw) => {
        const res = parseEntityGetResponse(raw);
        if (active && res.ok) setRecord(res.value.record);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [client, target, projectId, madeFor]);

  const subject = record
    ? recordLabel(schema, record)
    : target
      ? `${schema?.label ?? target.schemaId} ${target.entityId}`
      : undefined;

  if (proposal.status !== "pending" && proposal.status !== "committed") {
    const replaced = proposal.reject_reason === APPROVED_WITH_EDITS;
    const outcome = replaced ? "approved with your edits" : proposal.status;
    return (
      <p className="crt-chat-aside">
        Suggestion{subject ? ` for ${subject}` : ""} {outcome}
      </p>
    );
  }

  const offset = firstPatchOffset(proposal.patch_json);
  const committed = proposal.status === "committed";
  const makesVersion = parsed.ok && parsed.value.kind !== "checkpoint_pin";
  return (
    <ProposalCard
      projectId={projectId}
      headRev={headRev}
      proposal={proposal}
      schema={schema}
      record={record}
      subject={subject}
      client={client}
      checkpoints={props.checkpoints}
      scheme={props.scheme}
      links={
        links && (
          <>
            {target && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() =>
                  links.openEntity({
                    schemaId: target.schemaId,
                    entityId: target.entityId,
                    label: subject ?? target.entityId,
                  })
                }
              >
                Open record
              </Button>
            )}
            {(committed ? makesVersion : offset !== null) && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() =>
                  committed ? links.openChanges(madeFor, madeFor + 1) : links.openBytes(offset ?? 0)
                }
              >
                {committed ? "View changes" : "View bytes"}
              </Button>
            )}
          </>
        )
      }
      onCommitted={onCommitted}
      onBeforeApprove={props.onBeforeApprove}
      onRejected={() => onCommitted?.(headRev)}
    />
  );
}
