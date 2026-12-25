import { Button, Input } from "@kb.ui/react";
import { type FormEvent, type ReactNode, useState } from "react";
import { LoadLatestButton } from "../ui/LoadLatestButton";

export interface MilestoneProps {
  readonly label: ReactNode;
  /** Reports its own failure; the button only has to come back for another try. */
  readonly onLoadLatest?: () => Promise<void> | void;
  readonly restore?: { readonly label: string; readonly run: () => void };
  /** Saves this version under a name; resolves false when it could not. */
  readonly onSaveCheckpoint?: (name: string) => Promise<boolean>;
  readonly busy: boolean;
}

/** A thin line across the chat where the game changed. */
export function Milestone({
  label,
  onLoadLatest,
  restore,
  onSaveCheckpoint,
  busy,
}: MilestoneProps) {
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!(await onSaveCheckpoint?.(name.trim()))) return;
    setNaming(false);
    setName("");
  };
  const quiet = (text: string, run: () => void, ariaLabel?: string): ReactNode => (
    <Button variant="ghost" size="sm" aria-label={ariaLabel} disabled={busy} onClick={run}>
      {text}
    </Button>
  );

  return (
    <div className="crt-milestone">
      <div className="crt-milestone-line">
        <span className="crt-voice-counts">{label}</span>
        {onLoadLatest && <LoadLatestButton onLoad={onLoadLatest} />}
        {restore && quiet("Restore", restore.run, restore.label)}
        {onSaveCheckpoint && !naming && quiet("Save checkpoint", () => setNaming(true))}
      </div>
      {naming && (
        <form className="crt-checkpoint-form crt-arrive" onSubmit={(e) => void save(e)}>
          <Input
            label="Checkpoint name"
            size="sm"
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <Button type="submit" variant="secondary" size="sm" loading={busy}>
            Save
          </Button>
          {quiet("Cancel", () => setNaming(false))}
        </form>
      )}
    </div>
  );
}
