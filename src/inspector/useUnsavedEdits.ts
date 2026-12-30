import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import type { UnsavedAdjustment } from "../approvals/adjustments";
import type { PreviewRecord } from "../outcome/model";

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
  /** Values you changed on the map that the new version no longer has. */
  readonly gone?: readonly string[];
  /** Whose place another can take, though you have changes to them on the map. */
  readonly moved?: string | null;
}

/** What makes the next version: a suggestion, or going back to a version. Neither when unknown. */
export interface Next {
  readonly suggestion?: string;
  readonly version?: number;
}

export interface EditGuard {
  /** `part` is the open record's own changes, or a suggestion with half-typed text and its `name`. */
  readonly onUnsavedChange: (part: string, unsaved: boolean, name?: string) => void;
  /**
   * Asks before a new version if it would lose edits, except those of the part it saves.
   * `focusAfter` takes keyboard focus on a yes, as the pressed button can be gone by then.
   * `after` is what the new version has, if that is known.
   */
  readonly onBeforeCommit: (
    run: () => void,
    saves?: string,
    focusAfter?: FocusTarget,
    after?: readonly PreviewRecord[],
  ) => void;
}

/** As `onBeforeCommit`, before the game goes back to `version`, or to one that isn't known. */
export type BeforeRestore = (run: () => void, version?: number) => void;

export interface MapGuard extends EditGuard {
  /** Asks before whoever is picked is left. `focusAfter` is as for a new version. */
  readonly onLeave: (run: () => void, focusAfter?: FocusTarget) => void;
  /** The same for a review that goes to another map, which keeps all but half-typed text. */
  readonly onStep: (run: () => void, focusAfter?: FocusTarget) => void;
  /** Whether whoever is picked has unsaved changes or half-typed text of yours. */
  readonly hasOwn: () => boolean;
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

/** A record being made. It stays open across versions. */
export const NEW_RECORD = "new";
const isNew = (part: Part) => part.place === "record" && part.id === NEW_RECORD;

/** How long leaving waits for a save, before it asks anyway. */
const SAVE_WAIT_MS = 2000;

interface Reason {
  readonly leaving: boolean;
  readonly counts: (part: Part) => boolean;
  readonly focusAfter?: FocusTarget | undefined;
  readonly typed?: boolean;
  readonly gone?: readonly string[];
  readonly moved?: string | null;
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
 * Knows what holds unsaved edits, and asks before something loses them. `findGone` names your map
 * changes to what a new version lacks, `findMoved` whoever they are to if another can take the place.
 */
export function useUnsavedEdits(
  findAdjusted: () => readonly UnsavedAdjustment[],
  findGone: (after: readonly PreviewRecord[]) => readonly string[] = () => [],
  findMoved: (next: Next) => string | null = () => null,
) {
  const parts = useRef(new Map<string, Part>());
  const latestFind = useRef(findAdjusted);
  const latestGone = useRef(findGone);
  const latestMoved = useRef(findMoved);
  useEffect(() => {
    latestFind.current = findAdjusted;
    latestGone.current = findGone;
    latestMoved.current = findMoved;
  }, [findAdjusted, findGone, findMoved]);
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
      const { leaving, counts, focusAfter, typed = false, gone = [], fromMap = false } = reason;
      const { moved = null } = reason;
      const adjusted = latestFind
        .current()
        .map(({ id, name }): Part => ({ id, name, place: null }));
      const lost = [...parts.current.values(), ...adjusted].filter(counts);
      const by = window.event;
      // Escape held down after it closed the question would only open it again.
      const isHeld = by instanceof KeyboardEvent && by.key === "Escape" && by.repeat;
      const isFree = lost.length === 0 && gone.length === 0 && moved === null;
      if (!isFree && isHeld) return;
      // The last choice of where to go is the one that counts.
      if (leaving) dropPending();
      if (isFree) return run();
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
      const loses = { record, map, suggestions, leaving, typed, saving, gone, moved };
      setHeld({ run: go, lost: loses, focusAfter, fromMap, by });
      setAsking(true);
      isAsking.current = true;
    };
    const hasOwn = () => [...parts.current.values()].some(isOwnOnMap);
    const findMovedBy = (next: Next) => (hasOwn() ? latestMoved.current(next) : null);
    const guard = (place: Place): EditGuard => ({
      onUnsavedChange: (part, unsaved, name) => {
        if (unsaved) parts.current.set(`${place}:${part}`, { place, id: part, name });
        else parts.current.delete(`${place}:${part}`);
      },
      onBeforeCommit: (run, saves, focusAfter, after = []) => {
        // Its changes are saved from any card, but half-typed text on another card is lost.
        const isSaved = (part: Part) =>
          part.id === saves && (part.place === null || part.place === place);
        // Map edits and stashed return-stack drafts rebase onto the new version cleanly.
        const counts = (part: Part) =>
          !isSaved(part) && !isOwnOnMap(part) && !isStashed(part) && !isNew(part);
        const gone = latestGone.current(after);
        // The map's own save only changes values.
        const moved = saves === undefined ? null : findMovedBy({ suggestion: saves });
        ask(run, { leaving: false, counts, focusAfter, gone, moved, fromMap: place === "map" });
      },
    });
    const onBeforeRestore: BeforeRestore = (run, version) => {
      const counts = (part: Part) => !isOwnOnMap(part) && !isStashed(part) && !isNew(part);
      const moved = findMovedBy(version === undefined ? {} : { version });
      ask(run, { leaving: false, counts, moved });
    };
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
      hasOwn,
      onStay: dropPending,
      onSaving: (saving) => {
        isSaving.current = saving;
        if (!saving) pending.current?.askAgain();
      },
    };
    return {
      record: guard("record"),
      chat: { ...guard("chat"), onBeforeRestore },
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
