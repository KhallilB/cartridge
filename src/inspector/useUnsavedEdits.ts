import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import type { UnsavedAdjustment } from "../approvals/adjustments";

/** The open record with its suggestions, or the suggestions in the chat. */
type Place = "record" | "chat";

export interface LostEdits {
  /** The record's own changes, not those on a suggestion for it. */
  readonly record: boolean;
  /** What each edited suggestion is for. */
  readonly suggestions: readonly string[];
  /** True when they go away. A new version only makes suggestions out of date. */
  readonly leaving: boolean;
}

export interface EditGuard {
  /** `part` is the open record's own changes, or a suggestion with half-typed text and its `name`. */
  readonly onUnsavedChange: (part: string, unsaved: boolean, name?: string) => void;
  /**
   * Asks before a new version if it would lose edits, except those of the part it saves.
   * `focusAfter` takes keyboard focus on a yes, as the pressed button can be gone by then.
   */
  readonly onBeforeCommit: (run: () => void, saves?: string, focusAfter?: FocusTarget) => void;
}

type FocusTarget = RefObject<HTMLElement | null>;

interface Part {
  /** Null for changes to a suggestion, which outlast any card for it. */
  readonly place: Place | null;
  readonly id: string;
  /** Only a suggestion has one. */
  readonly name: string | undefined;
}

interface Held {
  readonly run: () => void;
  readonly lost: LostEdits;
  readonly focusAfter: FocusTarget | undefined;
}

/**
 * Knows what holds unsaved edits, and asks before something loses them. `findAdjusted` gives the
 * suggestions with changes that can still be saved, and is asked each time, as they can expire.
 */
export function useUnsavedEdits(findAdjusted: () => readonly UnsavedAdjustment[]) {
  const parts = useRef(new Map<string, Part>());
  const latestFind = useRef(findAdjusted);
  useEffect(() => {
    latestFind.current = findAdjusted;
  }, [findAdjusted]);
  /** Kept while the question fades out, so its words don't change. */
  const [held, setHeld] = useState<Held | null>(null);
  const [asking, setAsking] = useState(false);
  /** The same, but true at once and not when it is next drawn. */
  const isAsking = useRef(false);

  const guards = useMemo(() => {
    const ask = (
      run: () => void,
      leaving: boolean,
      counts: (part: Part) => boolean,
      focusAfter?: FocusTarget,
    ) => {
      const adjusted = latestFind
        .current()
        .map(({ id, name }): Part => ({ id, name, place: null }));
      const lost = [...parts.current.values(), ...adjusted].filter(counts);
      if (lost.length === 0) return run();
      // The same suggestion can have changes, and half-typed text in the chat and in Records.
      const names = new Map(
        lost.flatMap(({ id, name }) => (name === undefined ? [] : [[id, name] as const])),
      );
      const record = lost.some(({ name }) => name === undefined);
      setHeld({ run, lost: { record, suggestions: [...names.values()], leaving }, focusAfter });
      setAsking(true);
      isAsking.current = true;
    };
    const guard = (place: Place): EditGuard => ({
      onUnsavedChange: (part, unsaved, name) => {
        if (unsaved) parts.current.set(`${place}:${part}`, { place, id: part, name });
        else parts.current.delete(`${place}:${part}`);
      },
      onBeforeCommit: (run, saves, focusAfter) => {
        // Its changes are saved from any card, but half-typed text on another card is lost.
        const isSaved = (part: Part) =>
          part.id === saves && (part.place === null || part.place === place);
        ask(run, false, (part) => !isSaved(part), focusAfter);
      },
    });
    const isInRecord = ({ place }: Part) => place === "record";
    return {
      record: guard("record"),
      chat: guard("chat"),
      isAsking: () => isAsking.current,
      hasRecordEdits: () => [...parts.current.values()].some(isInRecord),
      leaveRecord: (run: () => void) => ask(run, true, isInRecord),
      leaveProject: (run: () => void) => ask(run, true, () => true),
    };
  }, []);

  const close = () => {
    setAsking(false);
    isAsking.current = false;
  };
  const question = {
    open: asking,
    lost: held?.lost,
    saveFocusRef: held?.focusAfter,
    onKeep: close,
    onDiscard: () => {
      close();
      held?.run();
    },
  };
  return { guards, question };
}
