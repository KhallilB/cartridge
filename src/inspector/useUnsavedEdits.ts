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
      const map = lost.some(isOnMap);
      const record = lost.some((part) => part.name === undefined && !isOnMap(part));
      const suggestions = [...names.values()];
      setHeld({ run: go, lost: { record, map, suggestions, leaving }, focusAfter });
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
        // Changes on the map outlast a new version.
        ask(run, false, (part) => !isSaved(part) && !isOnMap(part), focusAfter);
      },
    });
    const isInRecord = ({ place }: Part) => place === "record";
    const isInPanel = (part: Part) => isInRecord(part) || isOnMap(part);
    const map: MapGuard = {
      ...guard("map"),
      onLeave: (run, focusAfter) => ask(run, true, isOnMap, focusAfter),
    };
    return {
      record: guard("record"),
      chat: guard("chat"),
      map,
      isAsking: () => isAsking.current,
      hasPanelEdits: () => [...parts.current.values()].some(isInPanel),
      leaveRecord: (run: () => void) => ask(run, true, isInRecord),
      /** Opening a record leaves the one that is open, and the map if that is on show. */
      openRecord: (run: () => void) => ask(run, true, isInPanel),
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
