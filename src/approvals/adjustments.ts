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

/** Clears an adjusted or agent-suggested field back to the record's baseline. */
export function clearAdjustmentField(
  changes: Adjustments,
  edit: RecordEdit,
  field: string,
): Adjustments {
  return setField(
    changes,
    recordKey(edit),
    field,
    Object.hasOwn(edit.fields, field) ? null : undefined,
  );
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

/** What a message says that the person changed in one record of a suggestion. */
export interface Told {
  /** Null when it is no suggestion. */
  readonly suggestionId: string | null;
  readonly schemaId: string;
  readonly entityId: string;
  readonly fields: readonly (readonly [name: string, ...rest: unknown[]])[];
}

/** Why a replaced suggestion is held on to. */
export interface Held {
  /** The newest one when that was last looked at. */
  readonly newer: string;
  /** Whether the person chose to keep the older one over that. */
  readonly isChosen: boolean;
}

interface HalfTyped {
  readonly id: string;
  readonly errors: ByRecord<string>;
}

/** What a person changed in each suggestion, wherever it is shown. One per open project. */
export interface AdjustmentStore {
  get(proposalId: string): Adjustments;
  decision(proposalId: string): Decision | undefined;
  /** Active decisions by suggestion id, replaced on every start or end. */
  decisions(): ReadonlyMap<string, Decision>;
  /** Whether any suggestion is being decided. */
  deciding(): boolean;
  /** Locks the suggestion on every card until `end`. Null when it is locked already. */
  decide(proposalId: string, kind: Decision["kind"]): Decision | null;
  /** Every suggestion that has changes, by its id. */
  all(): ReadonlyMap<string, Adjusted>;
  /** Does nothing while it is being decided. Without `name`, it keeps the name it had. */
  set(proposalId: string, change: (old: Adjustments) => Adjustments, name?: string): void;
  /** Copies the changes that a message tells of. Its answer puts the earlier copy back on a failure. */
  sending(told: readonly Told[]): (failed: boolean) => void;
  /** What messages told of each suggestion, updated when a send starts, rolls back, or forgets. */
  told(): ReadonlyMap<string, Adjustments>;
  /** Whether it has changes, or half-typed text, that no message told of. */
  isUntold(proposalId: string): boolean;
  /** The replaced ones to hold on to. */
  held(): ReadonlyMap<string, Held>;
  hold(proposalId: string, held: Held): void;
  /** Lets go of a suggestion, and of what was changed in it. */
  forget(proposalId: string): void;
  /** Lets go of a suggestion replaced mid-turn; restores it if that send fails. */
  forgetReplaced(proposalId: string): void;
  /** Text on any card that can't be read as a value, by suggestion. The adjustments lack it. */
  halfTyped(): ReadonlyMap<object, HalfTyped>;
  /** Null once the card is gone. */
  setHalfTyped(card: object, typed: HalfTyped | null): void;
  subscribe(listener: () => void): () => void;
}

const without = <T>(all: ReadonlyMap<string, T>, id: string): ReadonlyMap<string, T> =>
  all.has(id) ? new Map([...all].filter(([other]) => other !== id)) : all;

/** In any order, as a change that was undone and made again goes last. */
const isSame = (a: Adjustments, b: Adjustments): boolean => {
  const inOrder = (all: Adjustments) =>
    Object.entries(all).flatMap(([key, own]) =>
      Object.entries(own).map(([name, value]) => JSON.stringify([key, name, value])),
    );
  return `${inOrder(a).sort()}` === `${inOrder(b).sort()}`;
};

export function createAdjustmentStore(): AdjustmentStore {
  let all: ReadonlyMap<string, Adjusted> = new Map();
  /** What messages told of each. */
  let told: ReadonlyMap<string, Adjustments> = new Map();
  let held: ReadonlyMap<string, Held> = new Map();
  let typed: ReadonlyMap<object, HalfTyped> = new Map();
  let decisions: ReadonlyMap<string, Decision> = new Map();
  const inFlight = new Set<Map<string, Adjustments>>();
  /** Silently replaced suggestions kept until their in-flight send finishes. */
  const deferred = new Map<string, { readonly adjusted: Adjusted; readonly copy: Adjustments }>();
  const listeners = new Set<() => void>();
  const tell = () => {
    for (const listener of listeners) listener();
  };
  const get = (id: string) => decisions.get(id)?.changes ?? all.get(id)?.changes ?? NO_ADJUSTMENTS;
  const isInFlight = (id: string) => {
    const copy = told.get(id);
    return copy !== undefined && [...inFlight].some((copies) => copies.get(id) === copy);
  };
  const drop = (id: string, keepDeferred = false): boolean => {
    const [nextAll, nextTold, nextHeld] = [without(all, id), without(told, id), without(held, id)];
    const hasTyped = [...typed.values()].some((each) => each.id === id);
    const hadDeferred = !keepDeferred && deferred.delete(id);
    if (nextAll === all && nextTold === told && nextHeld === held && !hasTyped && !hadDeferred)
      return false;
    [all, told, held] = [nextAll, nextTold, nextHeld];
    if (hasTyped) typed = new Map([...typed].filter(([, each]) => each.id !== id));
    return true;
  };
  const forget = (id: string) => {
    if (drop(id)) tell();
  };
  return {
    get,
    forget,
    forgetReplaced(id) {
      const copy = told.get(id);
      const saved = all.get(id);
      if (saved && copy && isInFlight(id)) deferred.set(id, { adjusted: saved, copy });
      if (drop(id, true)) tell();
    },
    told: () => told,
    held: () => held,
    hold(id, how) {
      held = new Map(held).set(id, how);
      tell();
    },
    isUntold: (id) =>
      !isSame(get(id), told.get(id) ?? NO_ADJUSTMENTS) ||
      [...typed.values()].some((each) => each.id === id),
    sending(message) {
      const copies = new Map<string, Adjustments>();
      for (const { suggestionId: id, fields, ...record } of message) {
        if (id === null) continue;
        const key = recordKey(record);
        const names = new Set(fields.map(([name]) => name));
        const own = Object.entries(get(id)[key] ?? {}).filter(([name]) => names.has(name));
        copies.set(id, { ...copies.get(id), [key]: Object.fromEntries(own) });
      }
      const earlier = told;
      told = new Map([...told, ...copies]);
      inFlight.add(copies);
      return (failed) => {
        inFlight.delete(copies);
        if (!failed) {
          for (const [id, copy] of copies) {
            if (deferred.get(id)?.copy === copy) deferred.delete(id);
          }
          return;
        }
        let changed = false;
        // One that was let go of explicitly stays that way; one silently replaced comes back.
        for (const [id, copy] of copies) {
          const saved = deferred.get(id);
          if (saved?.copy === copy) {
            deferred.delete(id);
            all = new Map(all).set(id, saved.adjusted);
          } else if (told.get(id) !== copy) {
            continue;
          }
          const before = earlier.get(id);
          told = before ? new Map(told).set(id, before) : without(told, id);
          changed = true;
        }
        if (changed) {
          // Ensure a new snapshot reference even when `told` had no earlier entry to restore.
          told = new Map(told);
          tell();
        }
      };
    },
    decision: (id) => decisions.get(id),
    decisions: () => decisions,
    deciding: () => decisions.size > 0,
    decide(id, kind) {
      if (decisions.has(id)) return null;
      let isSaved = false;
      const decision: Decision = {
        kind,
        changes: get(id),
        saved() {
          isSaved = true;
          all = without(all, id);
          tell();
        },
        end() {
          if (decisions.get(id) !== decision) return;
          decisions = without(decisions, id);
          // Not before, as until the project is read again the card would be gone too soon.
          if (isSaved) drop(id);
          tell();
        },
      };
      decisions = new Map(decisions).set(id, decision);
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
