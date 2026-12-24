import { type RefObject, useMemo, useRef, useState } from "react";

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
  /** `part` is a suggestion's id, with `name` for what it is for, or the open record's own changes. */
  readonly onUnsavedChange: (part: string, unsaved: boolean, name?: string) => void;
  /**
   * Asks before a new version if it would lose edits, except those of the part it saves.
   * `focusAfter` takes keyboard focus on a yes, as the pressed button can be gone by then.
   */
  readonly onBeforeCommit: (run: () => void, saves?: string, focusAfter?: FocusTarget) => void;
}

type FocusTarget = RefObject<HTMLElement | null>;

interface Part {
  readonly place: Place;
  readonly id: string;
  /** Only a suggestion has one. */
  readonly name: string | undefined;
}

interface Held {
  readonly run: () => void;
  readonly lost: LostEdits;
  readonly focusAfter: FocusTarget | undefined;
}

/** Knows what holds unsaved edits, and asks before something loses them. */
export function useUnsavedEdits() {
  const parts = useRef(new Map<string, Part>());
  /** Kept while the question fades out, so its words don't change. */
  const [held, setHeld] = useState<Held | null>(null);
  const [asking, setAsking] = useState(false);

  const guards = useMemo(() => {
    const ask = (
      run: () => void,
      leaving: boolean,
      counts: (part: Part, key: string) => boolean,
      focusAfter?: FocusTarget,
    ) => {
      const lost = [...parts.current].flatMap(([key, part]) => (counts(part, key) ? [part] : []));
      if (lost.length === 0) return run();
      // The same suggestion can be edited in the chat and in Records.
      const names = new Map(
        lost.flatMap(({ id, name }) => (name === undefined ? [] : [[id, name] as const])),
      );
      const record = lost.some(({ name }) => name === undefined);
      setHeld({ run, lost: { record, suggestions: [...names.values()], leaving }, focusAfter });
      setAsking(true);
    };
    const guard = (place: Place): EditGuard => ({
      onUnsavedChange: (part, unsaved, name) => {
        if (unsaved) parts.current.set(`${place}:${part}`, { place, id: part, name });
        else parts.current.delete(`${place}:${part}`);
      },
      onBeforeCommit: (run, saves, focusAfter) => {
        const isLost = (_: Part, key: string) => saves === undefined || key !== `${place}:${saves}`;
        ask(run, false, isLost, focusAfter);
      },
    });
    const isInRecord = ({ place }: Part) => place === "record";
    return {
      record: guard("record"),
      chat: guard("chat"),
      hasRecordEdits: () => [...parts.current.values()].some(isInRecord),
      leaveRecord: (run: () => void) => ask(run, true, isInRecord),
      leaveProject: (run: () => void) => ask(run, true, () => true),
    };
  }, []);

  const close = () => setAsking(false);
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
