import { Button, Dialog } from "@kb.ui/react";
import { useId, useRef, useState } from "react";
import { ActionTooltip } from "../ui/ActionTooltip";
import type { RecordAction } from "./reconcile";
import "../approvals/approvals.css";

interface RecordActionButtonProps {
  readonly label: string;
  readonly action: RecordAction;
  readonly detail: string;
  readonly isDanger?: boolean;
  readonly busy?: boolean;
  readonly onPress: () => void;
}

/** Stays in reach when it can't be used, so that why can be read. */
export function RecordActionButton(p: RecordActionButtonProps) {
  const { label, action, detail, isDanger = false, busy = false, onPress } = p;
  const id = useId();
  const { reason } = action;
  return (
    <>
      <ActionTooltip label={reason ?? detail}>
        <Button
          type="button"
          variant="secondary"
          size="sm"
          className={isDanger ? "crt-reject-btn" : undefined}
          loading={busy}
          disabled={reason !== null || busy}
          focusableWhenDisabled
          aria-describedby={reason === null ? undefined : id}
          onClick={onPress}
        >
          {label}
        </Button>
      </ActionTooltip>
      {reason !== null && (
        <span id={id} className="crt-sr-only">
          {reason}
        </span>
      )}
    </>
  );
}

interface DeleteRecordProps {
  /** What the record is called. */
  readonly title: string;
  readonly action: RecordAction;
  readonly busy: boolean;
  readonly onDelete: () => void;
}

/** Asks before it suggests deleting the open record. */
export function DeleteRecord({ title, action, busy, onDelete }: DeleteRecordProps) {
  const [asking, setAsking] = useState(false);
  const keep = useRef<HTMLButtonElement>(null);
  return (
    <>
      <RecordActionButton
        label="Delete record"
        action={action}
        detail="Suggest deleting this record"
        isDanger
        busy={busy}
        onPress={() => setAsking(true)}
      />
      <Dialog open={asking} onOpenChange={setAsking}>
        <Dialog.Content
          title={`Delete ${title}?`}
          description="This makes a suggestion. The record stays in the game until you approve it."
          data-theme="dark"
          className="crt-voice-reads"
          initialFocus={keep}
        >
          <Dialog.Actions>
            <Dialog.Close render={<Button ref={keep} type="button" variant="secondary" />}>
              Keep record
            </Dialog.Close>
            <Button
              type="button"
              variant="secondary"
              className="crt-reject-btn"
              onClick={() => {
                setAsking(false);
                onDelete();
              }}
            >
              Suggest delete
            </Button>
          </Dialog.Actions>
        </Dialog.Content>
      </Dialog>
    </>
  );
}
