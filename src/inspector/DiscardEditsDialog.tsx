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
  /** What led to the question. The same key press must not answer it. */
  readonly openedBy?: Event | undefined;
}

const ONLY_RECORD: LostEdits = { record: true, suggestions: [], leaving: true };

function inWords(lost: LostEdits): string {
  const { record, map = false, suggestions, leaving, typed, saving, gone = [], moved } = lost;
  if (typed) return "What you were typing isn't a value yet, and going to another map loses it.";
  const [name, ...others] = suggestions;
  const on = others.length > 0 ? `${suggestions.length} suggestions` : `the suggestion for ${name}`;
  if (!leaving) {
    const outdates = `makes your edits on ${on} out of date.`;
    const values = new Intl.ListFormat("en-GB").format(gone);
    const change = gone.length > 1 ? "changes to them" : "change to it";
    const loses = [
      ...(record ? ["Your changes to this record haven't been saved, and this loses them."] : []),
      ...(values
        ? [`This removes ${values}, so your unsaved ${change} on the map will be lost.`]
        : []),
      ...(moved
        ? [
            `This can put someone or something else in ${moved}'s place on the map, so your unsaved changes to ${moved} may be lost.`,
          ]
        : []),
    ];
    if (loses.length === 0) return `This ${outdates}`;
    return [...loses, ...(name === undefined ? [] : [`It also ${outdates}`])].join(" ");
  }
  const edits = [
    ...(record ? ["changes to this record"] : []),
    ...(map && !saving ? ["changes on the map"] : []),
    ...(name === undefined ? [] : [`edits on ${on}`]),
  ];
  const unsaved = `Your ${edits.join(" and your ")} haven't been saved. Leaving now loses them.`;
  if (!saving) return unsaved;
  const late =
    "Your changes on the map are still being saved. If that fails, leaving now loses them.";
  return edits.length > 0 ? `${unsaved} ${late}` : late;
}

export function DiscardEditsDialog({
  open,
  lost = ONLY_RECORD,
  onKeep,
  onDiscard,
  discardFocusRef,
  saveFocusRef,
  openedBy,
}: DiscardEditsDialogProps) {
  const discarded = useRef(false);
  /** Not for `moved`, as your changes are kept if nobody took their place. */
  const loses = lost.record || lost.leaving || Boolean(lost.gone?.length);
  const canLose = loses || Boolean(lost.moved);
  const focusAfter = canLose ? discardFocusRef : saveFocusRef;
  /** The button that asked to save can go away meanwhile, so the focus can't go back to it. */
  const isGone = () => !canLose && openedBy?.target instanceof Node && !openedBy.target.isConnected;
  const close = (discard: boolean) => {
    discarded.current = discard;
    if (discard) onDiscard();
    else onKeep();
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next, { event }) => {
        // The dialog is there before the press that opened it gets to the document.
        const isHeld = event instanceof KeyboardEvent && event.key === "Escape" && event.repeat;
        if (!next && !isHeld && (!event || event !== openedBy)) close(false);
      }}
    >
      <Dialog.Content
        title={loses ? "Discard unsaved edits?" : "Save a new version?"}
        description={inWords(lost)}
        data-theme="dark"
        className="crt-voice-reads"
        finalFocus={() => ((discarded.current || isGone()) && focusAfter?.current) || null}
      >
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="secondary" />}>Keep editing</Dialog.Close>
          <Button
            variant="secondary"
            className={loses ? "crt-reject-btn" : undefined}
            onClick={() => close(true)}
          >
            {loses ? "Discard edits" : "Save anyway"}
          </Button>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
