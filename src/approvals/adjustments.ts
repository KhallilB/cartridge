import { startTransition, useCallback, useEffect, useRef, useState } from "react";
import { type FieldValue, fieldValuesEqual } from "../inspector/model";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { type RecordEdit, evaluateProposal } from "./model";

/** By record, then field. Null puts a value back to what the game has. */
export type Adjustments = Readonly<Record<string, Readonly<Record<string, FieldValue | null>>>>;

export const NO_ADJUSTMENTS: Adjustments = {};

/** How adjustments name a record. */
export const recordKey = ({ schemaId, entityId }: Omit<RecordEdit, "fields">) =>
  `${schemaId}:${entityId}`;

/** A suggestion's edits with what the person changed in them. */
export const adjustedEdits = (
  suggested: readonly RecordEdit[],
  changes: Adjustments,
  schemas: readonly EntitySchema[] = [],
): readonly RecordEdit[] =>
  suggested.map((edit) => {
    const known = schemas.find(({ id }) => id === edit.schemaId)?.fields ?? [];
    const fields: Record<string, FieldValue> = {};
    for (const [name, value] of Object.entries({ ...edit.fields, ...changes[recordKey(edit)] })) {
      // An older suggestion can hold a value that is read only by now, which would be refused.
      const isReadOnly = known.find((f) => f.name === name)?.constraints.readonly === true;
      if (value !== null && !isReadOnly) fields[name] = value;
    }
    return { ...edit, fields };
  });

/** The changes with this value: gone when it is what was suggested, and null when the game has it. */
export function adjustField(
  changes: Adjustments,
  edit: RecordEdit,
  field: string,
  value: FieldValue,
  base: FieldValue | undefined,
): Adjustments {
  const isSuggested = fieldValuesEqual(edit.fields[field] ?? base, value);
  const next = fieldValuesEqual(base, value) ? null : value;
  return setField(changes, recordKey(edit), field, isSuggested ? undefined : next);
}

export type ByRecord<T> = Readonly<Record<string, Readonly<Record<string, T>>>>;
export function setField<T>(all: ByRecord<T>, key: string, field: string, value?: T): ByRecord<T> {
  if (all[key]?.[field] === value) return all;
  const { [field]: _, ...rest } = all[key] ?? {};
  return { ...all, [key]: value === undefined ? rest : { ...rest, [field]: value } };
}

interface Adjusted {
  readonly changes: Adjustments;
  /** What the suggestion is for. */
  readonly name: string;
}

/** What a pressed button is doing with a suggestion. */
export interface Decision {
  readonly kind: "approve" | "reject";
  /** What it had at the press. Every card shows it, and takes no other, until `end`. */
  readonly changes: Adjustments;
  /** Forgets the changes, now that they are saved. */
  saved(): void;
  end(): void;
}

interface HalfTyped {
  readonly id: string;
  readonly errors: ByRecord<string>;
}

/** What a person changed in each suggestion, wherever it is shown. One per open project. */
export interface AdjustmentStore {
  get(proposalId: string): Adjustments;
  decision(proposalId: string): Decision | undefined;
  /** Whether any suggestion is being decided. */
  deciding(): boolean;
  /** Locks the suggestion on every card until `end`. Null when it is locked already. */
  decide(proposalId: string, kind: Decision["kind"]): Decision | null;
  /** Every suggestion that has changes, by its id. */
  all(): ReadonlyMap<string, Adjusted>;
  /** Does nothing while it is being decided. Without `name`, it keeps the name it had. */
  set(proposalId: string, change: (old: Adjustments) => Adjustments, name?: string): void;
  /** Text on any card that can't be read as a value, by suggestion. The adjustments lack it. */
  halfTyped(): ReadonlyMap<object, HalfTyped>;
  /** Null once the card is gone. */
  setHalfTyped(card: object, typed: HalfTyped | null): void;
  subscribe(listener: () => void): () => void;
}

export function createAdjustmentStore(): AdjustmentStore {
  let all: ReadonlyMap<string, Adjusted> = new Map();
  let typed: ReadonlyMap<object, HalfTyped> = new Map();
  const decisions = new Map<string, Decision>();
  const listeners = new Set<() => void>();
  const tell = () => {
    for (const listener of listeners) listener();
  };
  const get = (id: string) => decisions.get(id)?.changes ?? all.get(id)?.changes ?? NO_ADJUSTMENTS;
  return {
    get,
    decision: (id) => decisions.get(id),
    deciding: () => decisions.size > 0,
    decide(id, kind) {
      if (decisions.has(id)) return null;
      const decision: Decision = {
        kind,
        changes: get(id),
        saved() {
          all = new Map([...all].filter(([other]) => other !== id));
          tell();
        },
        end() {
          if (decisions.get(id) !== decision) return;
          decisions.delete(id);
          tell();
        },
      };
      decisions.set(id, decision);
      tell();
      return decision;
    },
    all: () => all,
    set(id, change, name = all.get(id)?.name ?? "a record") {
      if (decisions.has(id)) return;
      const old = get(id);
      const changed = change(old);
      if (changed === old) return;
      const kept = Object.entries(changed).filter(([, own]) => Object.keys(own).length > 0);
      const next = new Map(all);
      if (kept.length === 0) next.delete(id);
      else next.set(id, { changes: Object.fromEntries(kept), name });
      all = next;
      tell();
    },
    halfTyped: () => typed,
    setHalfTyped(card, own) {
      if (!own && !typed.has(card)) return;
      const others = [...typed].filter(([other]) => other !== card);
      typed = new Map(own ? [...others, [card, own]] : others);
      tell();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
  };
}

/** The project's store, or one of its own for a card shown without a project around it. */
export function useAdjustmentStore(shared: AdjustmentStore | undefined): AdjustmentStore {
  const [own] = useState(createAdjustmentStore);
  return shared ?? own;
}

export interface UnsavedAdjustment {
  readonly id: string;
  readonly name: string;
}

/** One suggestion's changes. Those made on another card show a little later, so typing stays quick. */
export function useAdjustments(store: AdjustmentStore, id: string) {
  const [shown, setShown] = useState(() => store.get(id));
  const typing = useRef(false);
  useEffect(() => {
    const show = () => setShown(store.get(id));
    const follow = () => (typing.current ? show() : startTransition(show));
    // A change can come between drawing the card and listening here.
    show();
    return store.subscribe(follow);
  }, [store, id]);
  const change = useCallback<(...args: Parameters<AdjustmentStore["set"]>) => void>(
    (...args) => {
      typing.current = true;
      store.set(...args);
      typing.current = false;
    },
    [store],
  );
  return [shown, change] as const;
}

/** The adjusted suggestions that can still be approved, so their changes can still be lost. */
export const unsavedAdjustments = (
  store: AdjustmentStore,
  proposals: readonly ProposalSummary[],
  headRev: number,
): readonly UnsavedAdjustment[] =>
  proposals.flatMap((proposal) => {
    const adjusted = store.all().get(proposal.id);
    if (!adjusted || !evaluateProposal(proposal, headRev).eligible) return [];
    return [{ id: proposal.id, name: adjusted.name }];
  });
