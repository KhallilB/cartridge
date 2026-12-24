import { useMemo, useRef, useState } from "react";

/** The open record with its suggestions, or the suggestions in the chat. */
type Place = "record" | "chat";

export interface LostEdits {
  readonly record: boolean;
  /** What each edited suggestion in the chat is for. */
  readonly suggestions: readonly string[];
  /** True when they go away. A new version only makes the chat's suggestions out of date. */
  readonly leaving: boolean;
}

export interface EditGuard {
  /** `part` tells what holds edits in one place apart, and `name` says what a suggestion is for. */
  readonly onUnsavedChange: (part: string, unsaved: boolean, name?: string) => void;
  /** Asks before a new version if it would lose edits, except those of the part it saves. */
  readonly onBeforeCommit: (run: () => void, saves?: string) => void;
}

interface Part {
  readonly place: Place;
  readonly name: string;
}

interface Held {
  readonly run: () => void;
  readonly lost: LostEdits;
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
    ) => {
      const lost = [...parts.current].flatMap(([key, part]) => (counts(part, key) ? [part] : []));
      if (lost.length === 0) return run();
      const suggestions = lost.flatMap(({ place, name }) => (place === "chat" ? [name] : []));
      const record = lost.length > suggestions.length;
      setHeld({ run, lost: { record, suggestions, leaving } });
      setAsking(true);
    };
    const guard = (place: Place): EditGuard => ({
      onUnsavedChange: (part, unsaved, name = "") => {
        if (unsaved) parts.current.set(`${place}:${part}`, { place, name });
        else parts.current.delete(`${place}:${part}`);
      },
      onBeforeCommit: (run, saves) =>
        ask(run, false, (_, key) => saves === undefined || key !== `${place}:${saves}`),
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
    onKeep: close,
    onDiscard: () => {
      close();
      held?.run();
    },
  };
  return { guards, question };
}
