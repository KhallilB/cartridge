import { type ReactNode, useMemo } from "react";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, EntitySchema, ProposalSummary } from "../ipc/types";
import { formatVersionLabel, versionInWords } from "../ui/versionLabel";
import {
  type ParsedProposalPayload,
  type RecordEdit,
  count,
  parseProposalPayload,
  recordEditsIn,
  whatChangesIn,
} from "./model";
import { useEditedRecords } from "./useEditedRecords";
import { editedRecordLabels } from "./useSuggestedRecords";

export function summarize(
  payload: Exclude<ParsedProposalPayload, { kind: "record_edits" | "byte_patches" }>,
  checkpoints: readonly CheckpointRecord[] = [],
): ReactNode {
  switch (payload.kind) {
    case "bundle":
      return payload.words;
    case "replace_rom":
      return `Replaces the whole game with a changed copy of ${versionInWords(payload.sourceRev)}. ${count(payload.changedBytes, "byte")} changed.`;
    case "revert_to_revision":
      return `Restores ${versionInWords(payload.targetRevision)} as a new version`;
    case "checkpoint_pin":
      return (
        <>
          Saves {versionInWords(payload.rev)} as the checkpoint "<bdi>{payload.label}</bdi>"
        </>
      );
    case "checkpoint_rewind": {
      const saved = checkpoints.find((c) => c.id === payload.checkpointId);
      if (!saved) return "Restores a checkpoint as a new version";
      return (
        <>
          Restores the checkpoint "<bdi>{saved.label}</bdi>" ({formatVersionLabel(saved.rev)}) as a
          new version
        </>
      );
    }
  }
}

export const SUBJECTS: Readonly<Record<ParsedProposalPayload["kind"], string>> = {
  record_edits: "a record",
  byte_patches: "This suggestion doesn't say what it changes.",
  bundle: "linked records",
  replace_rom: "the whole game",
  revert_to_revision: "an earlier version",
  checkpoint_pin: "a checkpoint",
  checkpoint_rewind: "a checkpoint",
};

/** What a suggestion for several records is about, or undefined when it changes just one. */
export const severalRecords = (edits: readonly RecordEdit[]): string | undefined =>
  edits.length > 1 ? count(edits.length, "record") : undefined;

/** What one suggestion is about, read against the version it was made for. */
export function useSuggestionWords(
  client: StudioClient,
  projectId: string,
  { patch_json, expected_revision }: Pick<ProposalSummary, "patch_json" | "expected_revision">,
  schemas: readonly EntitySchema[],
) {
  const parsed = useMemo(() => parseProposalPayload(patch_json), [patch_json]);
  const edits = useMemo(() => recordEditsIn(parsed), [parsed]);
  const records = useEditedRecords(client, projectId, expected_revision, edits);
  return {
    parsed,
    edits,
    /** The records it changes, or undefined when it doesn't name any. */
    subject: severalRecords(edits) ?? editedRecordLabels(edits, schemas, records)[0],
    /** The agent's own sentence, when there is one. */
    words: whatChangesIn(parsed),
  };
}
