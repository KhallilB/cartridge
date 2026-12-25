import { Button, Dialog } from "@kb.ui/react";
import { type RefObject, useRef } from "react";
import type { LostEdits } from "./useUnsavedEdits";

export interface DiscardEditsDialogProps {
  readonly open: boolean;
  /** What saying yes loses. */
  readonly lost: LostEdits | undefined;
  readonly onKeep: () => void;
  readonly onDiscard: () => void;
  /** Takes focus after a discard, which removes the field that had it. */
  readonly discardFocusRef: RefObject<HTMLElement | null>;
  /** Takes focus after a yes that discards nothing. Without it, focus goes back. */
  readonly saveFocusRef?: RefObject<HTMLElement | null> | undefined;
}

const ONLY_RECORD: LostEdits = { record: true, suggestions: [], leaving: true };

function inWords({ record, map = false, suggestions, leaving }: LostEdits): string {
  const [name, ...others] = suggestions;
  const on = others.length > 0 ? `${suggestions.length} suggestions` : `the suggestion for ${name}`;
  if (!leaving) {
    const outdates = `makes your edits on ${on} out of date.`;
    if (!record) return `This ${outdates}`;
    const loses = "Your changes to this record haven't been saved, and this loses them.";
    return name === undefined ? loses : `${loses} It also ${outdates}`;
  }
  const edits = [
    ...(record ? ["changes to this record"] : []),
    ...(map ? ["changes on the map"] : []),
    ...(name === undefined ? [] : [`edits on ${on}`]),
  ];
  return `Your ${edits.join(" and your ")} haven't been saved. Leaving now loses them.`;
}

export function DiscardEditsDialog({
  open,
  lost = ONLY_RECORD,
  onKeep,
  onDiscard,
  discardFocusRef,
  saveFocusRef,
}: DiscardEditsDialogProps) {
  const discarded = useRef(false);
  const discards = lost.record || lost.leaving;
  const focusAfter = discards ? discardFocusRef : saveFocusRef;
  const close = (discard: boolean) => {
    discarded.current = discard;
    if (discard) onDiscard();
    else onKeep();
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && close(false)}>
      <Dialog.Content
        title={discards ? "Discard unsaved edits?" : "Save a new version?"}
        description={inWords(lost)}
        data-theme="dark"
        className="crt-voice-reads"
        finalFocus={() => (discarded.current && focusAfter?.current) || null}
      >
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="secondary" />}>Keep editing</Dialog.Close>
          <Button
            variant="secondary"
            className={discards ? "crt-reject-btn" : undefined}
            onClick={() => close(true)}
          >
            {discards ? "Discard edits" : "Save anyway"}
          </Button>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
