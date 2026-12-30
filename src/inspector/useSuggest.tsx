import { Button } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { AuthoringDiagnostic, EntityResource, ProposalSummary } from "../ipc/types";
import { SlimAlert } from "../ui/SlimAlert";
import type { Change } from "./movedRecords";
import {
  type SuggestResult,
  type SuggestTarget,
  asSentence,
  createAttempts,
  placeDiagnostics,
  suggestRecord,
} from "./reconcile";

/** A suggestion that was just made from Records. */
export interface MadeSuggestion {
  readonly proposal: ProposalSummary;
  readonly warnings: readonly AuthoringDiagnostic[];
  readonly change: Change;
}

/** Told before it is sent, as the answer can be lost or come too late. */
export type OnSending = (requestId: string, change: Change) => void;

interface Held {
  readonly scope: string;
  readonly op: EntityResource["op"] | null;
  readonly busy: boolean;
  readonly result: Exclude<SuggestResult, { readonly kind: "suggested" }> | null;
  /** Fields changed since, whose problems no longer hold. */
  readonly cleared: ReadonlySet<string>;
}

/**
 * Sends one change at a time through `authoring_reconcile`. `scope` is the record and version it is
 * about: once that changes, an answer on its way is dropped.
 */
export function useSuggest(
  target: SuggestTarget | null,
  scope: string,
  onSuggested: (made: MadeSuggestion) => void,
  onSending?: OnSending,
) {
  const none: Held = { scope, op: null, busy: false, result: null, cleared: new Set() };
  const [held, setHeld] = useState(none);
  const now = held.scope === scope ? held : none;
  // Or one that was dropped would still look busy on the way back to it.
  if (held.scope !== scope) setHeld(none);
  /** The one on its way that is still wanted. */
  const sending = useRef<object | null>(null);
  const [attempts] = useState(createAttempts);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another scope drops what is on its way.
  useEffect(
    () => () => {
      sending.current = null;
    },
    [scope],
  );

  const suggest = async (resource: EntityResource) => {
    // Set at once, as a second press can come before this is drawn as busy.
    if (!target || sending.current !== null) return;
    const sent = {};
    sending.current = sent;
    const { op } = resource;
    const isWanted = () => sending.current === sent;
    setHeld({ ...none, op, busy: true });
    const attempt = attempts.start(target, resource);
    onSending?.(attempt.id, resource);
    const result = await suggestRecord(target, attempt.resource, attempt.id, isWanted);
    if (result.kind === "suggested" || (result.kind === "failed" && result.spent))
      attempts.end(attempt);
    if (!isWanted()) return;
    sending.current = null;
    if (result.kind !== "suggested") return setHeld({ ...none, op, result });
    setHeld(none);
    onSuggested({
      proposal: result.proposal,
      warnings: result.warnings,
      change: resource,
    });
  };

  return {
    busy: now.busy ? now.op : null,
    suggest,
    clearField: (name: string) =>
      setHeld((prev) => ({ ...prev, cleared: new Set([...prev.cleared, name]) })),
    reset: () => setHeld(none),
    /** Problems by field, and those about no field `onScreen`. */
    problems: (onScreen: ReadonlySet<string>): Problems => {
      const { result, op, cleared } = now;
      const isDelete = op === "delete";
      if (result === null) return NO_PROBLEMS;
      if (result.kind === "conflict")
        return { fields: {}, title: "The game changed in the meantime.", isConflict: true };
      if (result.kind === "failed")
        return { fields: {}, title: "No suggestion was made.", text: result.message };
      if (result.kind === "unknown") {
        const text = `${asSentence(result.message)} Try again. It won't be added twice.`;
        return { fields: {}, title: "It may not have been suggested.", text };
      }
      const placed = placeDiagnostics(result.diagnostics, isDelete ? new Set() : onScreen);
      const left = Object.entries(placed.fields).filter(([name]) => !cleared.has(name));
      const fields = Object.fromEntries(left);
      if (placed.rest.length === 0) return { fields };
      const title = isDelete ? "It can't be deleted." : "It can't be suggested yet.";
      return { fields, title, text: placed.rest.join(" ") };
    },
  };
}

export interface Problems {
  readonly fields: Readonly<Record<string, string>>;
  readonly title?: string;
  readonly text?: string;
  readonly isConflict?: boolean;
}
const NO_PROBLEMS: Problems = { fields: {} };

/** Whatever is wrong with no field to show it on. */
export function ProblemNotice(p: {
  readonly problems: Problems;
  /** What to do after a conflict, and how. */
  readonly conflict: string;
  readonly onReload?: (() => void) | undefined;
}) {
  const { title, text, isConflict = false } = p.problems;
  if (title === undefined) return null;
  const reload = isConflict && p.onReload && (
    <Button type="button" variant="secondary" size="sm" onClick={p.onReload}>
      Reload
    </Button>
  );
  return (
    <SlimAlert tone="danger" title={title} actions={reload}>
      {isConflict ? p.conflict : text}
    </SlimAlert>
  );
}
