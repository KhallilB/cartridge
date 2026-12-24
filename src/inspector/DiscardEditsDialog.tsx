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
}

const ONLY_RECORD: LostEdits = { record: true, suggestions: [], leaving: true };

function inWords({ record, suggestions, leaving }: LostEdits): string {
  const [name, ...others] = suggestions;
  const on = others.length > 0 ? `${suggestions.length} suggestions` : `the suggestion for ${name}`;
  if (record && !leaving && name !== undefined)
    return `Your changes to this record haven't been saved, and this loses them. It also makes your edits on ${on} out of date.`;
  if (!record && !leaving) return `This makes your edits on ${on} out of date.`;
  const edits = [
    ...(record ? ["changes to this record"] : []),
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
}: DiscardEditsDialogProps) {
  const discarded = useRef(false);
  const close = (discard: boolean) => {
    discarded.current = discard;
    if (discard) onDiscard();
    else onKeep();
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && close(false)}>
      <Dialog.Content
        title="Discard unsaved edits?"
        description={inWords(lost)}
        data-theme="dark"
        className="crt-voice-reads"
        finalFocus={() => (discarded.current && lost.record ? discardFocusRef.current : null)}
      >
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="secondary" />}>Keep editing</Dialog.Close>
          <Button variant="secondary" className="crt-reject-btn" onClick={() => close(true)}>
            Discard edits
          </Button>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
