import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import type { UnsavedAdjustment } from "../approvals/adjustments";

/** The open record with its suggestions, the suggestions in the chat, or whoever is picked on the map. */
type Place = "record" | "chat" | "map";

export interface LostEdits {
  /** The record's own changes, not those on a suggestion for it. */
  readonly record: boolean;
  /** Changes made beside the map. */
  readonly map?: boolean;
  /** What each edited suggestion is for. */
  readonly suggestions: readonly string[];
  /** True when they go away. A new version only makes suggestions out of date. */
  readonly leaving: boolean;
  /** Only half-typed text on the map goes. Values made there are kept. */
  readonly typed?: boolean;
  /** Whether the changes on the map are on their way, so they may not be lost. */
  readonly saving?: boolean;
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

export interface MapGuard extends EditGuard {
  /** Asks before whoever is picked is left. `focusAfter` is as for a new version. */
  readonly onLeave: (run: () => void, focusAfter?: FocusTarget) => void;
  /** The same for a review that goes to another map, which keeps all but half-typed text. */
  readonly onStep: (run: () => void, focusAfter?: FocusTarget) => void;
  /** Whoever is picked was chosen again, so nothing waits to leave them any more. */
  readonly onStay: () => void;
  /** While its changes are being saved, leaving waits for the answer. */
  readonly onSaving: (saving: boolean) => void;
}

export type FocusTarget = RefObject<HTMLElement | null>;

interface Part {
  /** Null for changes to a suggestion, which outlast any card for it. */
  readonly place: Place | null;
  readonly id: string;
  /** Only a suggestion has one. */
  readonly name: string | undefined;
}

const isOnMap = ({ place }: Part) => place === "map";
/** Whoever is picked, and not half-typed text on a suggestion beside the map. */
const isOwnOnMap = (part: Part) => isOnMap(part) && part.name === undefined;
/** Return-stack parent drafts preserved and rebased across child commits. */
const isStashed = (part: Part) => part.place === "record" && part.id === "stashed";

/** How long leaving waits for a save, before it asks anyway. */
const SAVE_WAIT_MS = 2000;

interface Reason {
  readonly leaving: boolean;
  readonly counts: (part: Part) => boolean;
  readonly focusAfter?: FocusTarget | undefined;
  readonly typed?: boolean;
  /** Whether `focusAfter` takes the focus also after a discard. */
  readonly fromMap?: boolean;
}

interface Held {
  readonly run: () => void;
  readonly lost: LostEdits;
  readonly focusAfter: FocusTarget | undefined;
  readonly fromMap: boolean;
  /** The event that led to the question. */
  readonly by: Event | undefined;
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
  const isSaving = useRef(false);
  /** Whoever wants to leave during a save waits here for its answer. */
  const pending = useRef<{ readonly timer: number; readonly askAgain: () => void } | null>(null);

  const guards = useMemo(() => {
    const dropPending = () => {
      clearTimeout(pending.current?.timer);
      pending.current = null;
    };
    const ask = (run: () => void, reason: Reason, late = false) => {
      const { leaving, counts, focusAfter, typed = false, fromMap = false } = reason;
      const adjusted = latestFind
        .current()
        .map(({ id, name }): Part => ({ id, name, place: null }));
      const lost = [...parts.current.values(), ...adjusted].filter(counts);
      const by = window.event;
      // Escape held down after it closed the question would only open it again.
      const isHeld = by instanceof KeyboardEvent && by.key === "Escape" && by.repeat;
      if (lost.length > 0 && isHeld) return;
      // The last choice of where to go is the one that counts.
      if (leaving) dropPending();
      if (lost.length === 0) return run();
      const map = lost.some(isOwnOnMap);
      const saving = map && isSaving.current;
      if (saving && !late) {
        const askAgain = (late = false) => {
          dropPending();
          ask(run, reason, late);
        };
        const timer = window.setTimeout(() => askAgain(true), SAVE_WAIT_MS);
        pending.current = { timer, askAgain };
        return;
      }
      const go = () => {
        // Gone at once, or what `run` leaves next would ask about them again.
        if (leaving)
          for (const [key, part] of parts.current) if (counts(part)) parts.current.delete(key);
        run();
      };
      // The same suggestion can have changes, and half-typed text in the chat and in Records.
      const names = new Map(
        lost.flatMap(({ id, name }) => (name === undefined ? [] : [[id, name] as const])),
      );
      const record = lost.some((part) => part.name === undefined && !isOnMap(part));
      const suggestions = [...names.values()];
      const loses = { record, map, suggestions, leaving, typed, saving };
      setHeld({ run: go, lost: loses, focusAfter, fromMap, by });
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
        // Map edits and stashed return-stack drafts rebase onto the new version cleanly.
        const counts = (part: Part) => !isSaved(part) && !isOwnOnMap(part) && !isStashed(part);
        ask(run, { leaving: false, counts, focusAfter, fromMap: place === "map" });
      },
    });
    const isInRecord = ({ place }: Part) => place === "record";
    const isInPanel = (part: Part) => isInRecord(part) || isOnMap(part);
    const map: MapGuard = {
      ...guard("map"),
      onLeave: (run, focusAfter) =>
        ask(run, { leaving: true, counts: isOnMap, focusAfter, fromMap: true }),
      onStep: (run, focusAfter) => {
        const counts = (part: Part) => isOnMap(part) && part.id === "typed";
        ask(run, { leaving: true, typed: true, counts, focusAfter, fromMap: true });
      },
      onStay: dropPending,
      onSaving: (saving) => {
        isSaving.current = saving;
        if (!saving) pending.current?.askAgain();
      },
    };
    return {
      record: guard("record"),
      chat: guard("chat"),
      map,
      isAsking: () => isAsking.current,
      hasPanelEdits: () => [...parts.current.values()].some(isInPanel),
      leaveRecord: (run: () => void) => ask(run, { leaving: true, counts: isInRecord }),
      /** Checks only the currently open child record, leaving stashed parent drafts intact. */
      leaveCurrentRecord: (run: () => void, focusAfter?: FocusTarget) =>
        ask(run, {
          leaving: true,
          counts: (part) => isInRecord(part) && !isStashed(part),
          focusAfter,
        }),
      /** Opening a record leaves the one that is open, and the map if that is on show. */
      openRecord: (run: () => void) => ask(run, { leaving: true, counts: isInPanel }),
      leaveProject: (run: () => void) => ask(run, { leaving: true, counts: () => true }),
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
    mapFocusRef: held?.fromMap ? held.focusAfter : undefined,
    openedBy: held?.by,
    onKeep: close,
    onDiscard: () => {
      close();
      held?.run();
    },
  };
  return { guards, question };
}
