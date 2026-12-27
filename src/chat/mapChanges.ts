import { memo, useLayoutEffect, useMemo, useState, useSyncExternalStore } from "react";
import { type AdjustmentStore, recordKey, useAdjustmentStore } from "../approvals/adjustments";
import {
  type RecordEdit,
  evaluateProposal,
  parseProposalPayload,
  recordEditsIn,
} from "../approvals/model";
import { useSuggestedRecords } from "../approvals/useSuggestedRecords";
import type { ProposalSummary } from "../ipc/types";
import { type MapLook, type MapMark, refKey } from "../map/look";
import { type MapStore, useMapState } from "../map/mapStore";
import type { RecordRef } from "../outcome/model";
import {
  type ShownRecord,
  type ShownRecords,
  changesIn,
  createShownRecords,
} from "../outcome/shownRecords";
import type { MapSource } from "./MapChip";
import { type Changes, plainName, plainText } from "./context";

const isRef = (
  { schemaId, entityId }: Pick<RecordEdit, "schemaId" | "entityId">,
  ref?: RecordRef,
) => ref !== undefined && refKey(ref) === refKey({ schema_id: schemaId, id: entityId });

/** Whether a record is that of this person, or the one behind them. */
export const isOf = (edit: Pick<RecordEdit, "schemaId" | "entityId">, mark: MapMark | null) =>
  isRef(edit, mark?.record) || isRef(edit, mark?.linked);

/** Whether someone else on the map goes by this name. */
export const isShared = (
  look: MapLook | null,
  { name, ...mark }: Pick<MapMark, "name" | "record">,
) =>
  look?.marks.some(
    (other) =>
      plainName(other.name) === plainName(name) &&
      (!mark.record || !other.record || refKey(other.record) !== refKey(mark.record)),
  ) ?? false;

/** Whose change it is on this map. A fight that others share too is that of whoever is picked. */
const ownerOf = (edit: RecordEdit, look: MapLook | null, picked: MapMark | null) =>
  look?.marks.find(({ record }) => isRef(edit, record)) ??
  [picked, ...(look?.marks ?? [])].find((mark) => isRef(edit, mark?.linked));

const editsIn = ({ patch_json }: ProposalSummary) =>
  recordEditsIn(parseProposalPayload(patch_json));

export interface ChangesSource extends MapSource {
  readonly map: MapStore;
  readonly proposals: readonly ProposalSummary[];
  readonly adjustments: AdjustmentStore | undefined;
  /** What the editor on the map shows. */
  readonly onMap: ShownRecords;
}

type SuggestionProps = Pick<ChangesSource, "client" | "projectId" | "schemas"> & {
  readonly proposal: ProposalSummary;
  readonly adjustments: AdjustmentStore;
  readonly shown: ShownRecords;
};

/** Tells what a suggestion's card shows, also while there is none. It asks what the card asks. */
export const AdjustedSuggestion = memo(function AdjustedSuggestion(p: SuggestionProps) {
  const { proposal, shown } = p;
  const suggested = useMemo(() => editsIn(proposal), [proposal]);
  const { records, names, loading, updating, failed } = useSuggestedRecords({
    ...p,
    proposalId: proposal.id,
    subject: undefined,
    rev: proposal.expected_revision,
    suggested,
    open: true,
    asSuggested: false,
  });
  useLayoutEffect(() => {
    if (loading) return;
    for (const { key, label, schema, preview, values, errors } of records)
      if (schema)
        shown.show(`${proposal.id} ${key}`, {
          ...{ label, schema, preview, values, errors, names, updating, failed },
        });
  });
  useLayoutEffect(
    () => () => {
      for (const edit of suggested) shown.show(`${proposal.id} ${recordKey(edit)}`, null);
    },
    [shown, proposal.id, suggested],
  );
  return null;
});

/**
 * What you changed and didn't save, as far as Save would take it: about whoever is picked, or with a
 * review open in that suggestion. The adjusted suggestions have to be drawn for theirs to be known.
 */
export function useMapChanges(
  source: ChangesSource,
  look: MapLook | null,
  picked: MapMark | null,
): { readonly changes: readonly Changes[]; readonly suggestions: readonly SuggestionProps[] } {
  const { client, projectId, headRev, schemas, map, proposals, onMap } = source;
  const reviewId = useMapState(map, (state) => state.review?.proposalId ?? null);
  const adjustments = useAdjustmentStore(source.adjustments);
  const adjusted = useSyncExternalStore(adjustments.subscribe, adjustments.all);
  const typed = useSyncExternalStore(adjustments.subscribe, adjustments.halfTyped);
  const own = useSyncExternalStore(onMap.subscribe, onMap.get);
  const [shown] = useState(createShownRecords);
  const suggested = useSyncExternalStore(shown.subscribe, shown.get);

  const toChanges = (
    record: ShownRecord,
    suggestionId: string | null,
    asked?: readonly string[],
  ) => {
    const { schema, preview } = record;
    const [schemaId, entityId] = [preview.schema_id, preview.entity_id];
    const edit = { schemaId, entityId, fields: {} };
    const found = changesIn(record, asked);
    if (found.length === 0) return [];
    const owner = ownerOf(edit, look, picked);
    const number = `record ${entityId} in ${schema.label}`;
    const name = record.label ?? number;
    const elsewhere = isShared(look, { name }) ? `${name} (${number})` : name;
    return [
      {
        kind: "changes" as const,
        ...{ suggestionId, schemaId, entityId },
        isAside: suggestionId !== null && reviewId === null,
        label: owner?.name ?? elsewhere,
        at: owner && isShared(look, owner) ? { x: owner.x, y: owner.y } : undefined,
        words: found.map(({ field, value, words }) => {
          const label = plainText(field.label);
          return value ? `${label} ${plainText(words) || "(blank)"}` : `${label} as in the game`;
        }),
        fields: found.map(({ field, value }) => [field.name, value ?? null] as const),
      },
    ];
  };
  const asked = proposals.filter((p) => {
    if (!adjusted.has(p.id)) return false;
    if (reviewId !== null) return p.id === reviewId;
    const canSave = evaluateProposal(p, headRev).eligible;
    return canSave && editsIn(p).some((edit) => isOf(edit, picked));
  });
  return {
    changes: [
      ...(reviewId === null ? [picked?.record, picked?.linked] : []).flatMap((ref) => {
        const record = ref && own.get(`${ref.schema_id}:${ref.id}`);
        return record ? toChanges(record, null) : [];
      }),
      ...asked.flatMap((p) =>
        editsIn(p).flatMap((edit) => {
          const record = suggested.get(`${p.id} ${recordKey(edit)}`);
          if (!record || (reviewId === null && !isOf(edit, picked))) return [];
          const unread = [...typed.values()].filter(({ id }) => id === p.id);
          const errors = Object.assign(
            {},
            record.errors,
            ...unread.map((t) => t.errors[recordKey(edit)]),
          );
          const own = Object.keys(adjusted.get(p.id)?.changes[recordKey(edit)] ?? {});
          return toChanges({ ...record, errors }, p.id, own);
        }),
      ),
    ],
    suggestions: asked.map((proposal) => ({
      client,
      projectId,
      schemas,
      proposal,
      adjustments,
      shown,
    })),
  };
}
