import { Button } from "@kb.ui/react";
import { type RefObject, useMemo, useRef } from "react";
import { ProposalCard, severalRecords } from "../approvals/ProposalCard";
import { isOutside, placesIn } from "../approvals/bytePlaces";
import {
  firstPatchOffset,
  parseProposalPayload,
  patchesToShow,
  recordEditsIn,
  whatChangesIn,
} from "../approvals/model";
import { useEditedRecords } from "../approvals/useEditedRecords";
import { editedRecordLabels } from "../approvals/useSuggestedRecords";
import { APPROVED_WITH_EDITS } from "../approvals/versionActions";
import type { EditGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import type { EntitySelection } from "../state/studioStore";
import { useMakeRoom } from "../ui/useMakeRoom";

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
  /** Undefined when the game's size isn't known. */
  readonly romSize: number | undefined;
  readonly proposal: ProposalSummary;
  readonly schemas: readonly EntitySchema[];
  readonly checkpoints?: readonly CheckpointRecord[];
  readonly links?: ChatLinks;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeCommit?: EditGuard["onBeforeCommit"];
  readonly onUnsavedChange?: EditGuard["onUnsavedChange"];
}

/** A suggestion that was turned down or replaced, in one line. */
function ClosedSuggestion(
  p: ChatProposalCardProps & { readonly line: RefObject<HTMLParagraphElement | null> },
) {
  const { client, projectId, proposal, schemas, line } = p;
  const { patch_json, expected_revision, status, reject_reason } = proposal;
  const parsed = useMemo(() => parseProposalPayload(patch_json), [patch_json]);
  const edits = useMemo(() => recordEditsIn(parsed), [parsed]);
  const records = useEditedRecords(client, projectId, expected_revision, edits);
  const subject = severalRecords(edits) ?? editedRecordLabels(edits, schemas, records)[0];
  const words = whatChangesIn(parsed);
  if (words)
    return (
      <p ref={line} tabIndex={-1} className="crt-chat-aside crt-one-line" title={words}>
        Suggestion {status}: <bdi>{words}</bdi>
      </p>
    );
  return (
    <p ref={line} tabIndex={-1} className="crt-chat-aside">
      Suggestion{subject ? ` for ${subject}` : ""}{" "}
      {reject_reason === APPROVED_WITH_EDITS ? "approved with your edits" : status}
    </p>
  );
}

/** A suggestion in the conversation. Turned down, its card lifts away from the line it becomes. */
export function ChatProposalCard(props: ChatProposalCardProps) {
  const place = useRef<HTMLDivElement>(null);
  useMakeRoom(place);
  return (
    <div ref={place} className="crt-chat-suggestion">
      <Suggestion {...props} />
    </div>
  );
}

/** Read against the version it was made for. */
function Suggestion(props: ChatProposalCardProps) {
  const { proposal, headRev, links, onCommitted, onBeforeCommit, ...card } = props;
  const { status, patch_json, expected_revision: madeFor } = proposal;
  const line = useRef<HTMLParagraphElement>(null);
  if (status !== "pending" && status !== "committed")
    return <ClosedSuggestion {...props} line={line} />;

  const parsed = parseProposalPayload(patch_json);
  // A suggestion that isn't for a record keeps its addresses behind "Show bytes".
  const folded = parsed.ok && parsed.value.kind === "byte_patches";
  const bytes = patchesToShow(parsed, card.schemas);
  const [place, ...others] = bytes ? placesIn(bytes) : [];
  // Each address on the card opens its own place, so this is only for a single one.
  const single = !folded && place && others.length === 0 && !isOutside(place, card.romSize);
  const offset = !bytes ? firstPatchOffset(patch_json) : single ? place.offset : null;
  const committed = status === "committed";
  const makesVersion = parsed.ok && parsed.value.kind !== "checkpoint_pin";
  return (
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
        makesVersion && onBeforeCommit ? (run) => onBeforeCommit(run, proposal.id) : undefined
      }
      onRejected={() => onCommitted?.(headRev)}
    />
  );
}
