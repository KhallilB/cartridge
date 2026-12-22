import { Button, Dialog } from "@kb.ui/react";
import { type RefObject, useRef } from "react";

export interface DiscardEditsDialogProps {
  readonly open: boolean;
  readonly onKeep: () => void;
  readonly onDiscard: () => void;
  /** Takes focus after a discard, which removes the field that had it. */
  readonly discardFocusRef: RefObject<HTMLElement | null>;
}

export function DiscardEditsDialog({
  open,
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
        description="Your changes to this record haven't been saved. Leaving now loses them."
        data-theme="dark"
        className="crt-voice-reads"
        finalFocus={() => (discarded.current ? discardFocusRef.current : null)}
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
