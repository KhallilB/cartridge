import { Button, Input } from "@kb.ui/react";
import { type FormEvent, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, StudioEvent } from "../ipc/types";
import { RoomyList } from "../ui/RoomyList";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";
import { VersionLine } from "./VersionLine";
import { useCheckpoints } from "./useCheckpoints";
import type { VersionNames } from "./useVersionNames";
import { restoreCheckpoint, whyNotSaved } from "./versionActions";
import "./timeline.css";

export interface CheckpointsPanelProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly names: VersionNames;
  readonly activity: readonly StudioEvent[];
  readonly onCommitted: (rev: number) => void | Promise<void>;
  readonly onBeforeRestore: (run: () => void) => void;
  readonly onNotify: (n: { title: string; description: string; type: "success" }) => void;
}

/** Named versions to come back to. Rewinding adds a version; it never removes one. */
export function CheckpointsPanel(props: CheckpointsPanelProps) {
  const { client, projectId, headRev, activity, onCommitted, onBeforeRestore, onNotify } = props;
  const { items, total, error: listError } = useCheckpoints(client, projectId, activity);
  const [label, setLabel] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [failure, setFailure] = useState<{ title: string; message: string } | null>(null);
  const head = formatVersionLabel(headRev);

  const attempt = async (key: string, title: string, task: () => Promise<void>) => {
    if (busy !== null) return;
    setFailure(null);
    setBusy(key);
    try {
      await task();
    } catch (err) {
      setFailure({ title, message: whyNotSaved(err) });
    } finally {
      setBusy(null);
    }
  };

  const save = (e: FormEvent) => {
    e.preventDefault();
    void attempt("save", "Checkpoint not saved.", async () => {
      const name = label.trim() || head;
      const params = { project_id: projectId, rev: headRev, label: name };
      await client.invokeCommand("checkpoint_pin", params);
      setLabel("");
      onNotify({ title: "Checkpoint saved", description: `${name} (${head})`, type: "success" });
    });
  };

  const restore = ({ id, rev }: CheckpointRecord) =>
    onBeforeRestore(
      () =>
        void attempt(id, "Not restored.", async () => {
          const next = await restoreCheckpoint(client, projectId, id, headRev);
          await onCommitted(next);
          const description = `${formatVersionLabel(rev)} is now saved as ${formatVersionLabel(next)}.`;
          onNotify({ title: "Checkpoint restored", description, type: "success" });
        }),
    );

  return (
    <div className="crt-checkpoints">
      <form className="crt-checkpoint-form" onSubmit={save}>
        <Input
          label={`Name ${head}`}
          size="sm"
          placeholder="Before the boss change"
          value={label}
          onChange={(e) => setLabel(e.target.value)}
        />
        <Button type="submit" variant="secondary" size="sm" loading={busy === "save"}>
          Save checkpoint
        </Button>
      </form>
      {failure && (
        <SlimAlert tone="danger" title={failure.title}>
          {failure.message}
        </SlimAlert>
      )}
      {listError && (
        <SlimAlert tone="danger" title="Checkpoints can't be read.">
          {listError}
        </SlimAlert>
      )}
      {!listError && items.length === 0 && (
        <p className="wb-empty">No checkpoints yet. Save one before a change you might undo.</p>
      )}
      <RoomyList className="crt-timeline-list" aria-label="Checkpoints">
        {items.map((item) => (
          <li key={item.id} className="crt-timeline-row">
            <span className="crt-checkpoint">
              <bdi className="crt-checkpoint-name">{item.label}</bdi>{" "}
              <VersionLine rev={item.rev} names={props.names} />
            </span>
            <Button
              variant="secondary"
              size="sm"
              aria-label={`Restore ${item.label}`}
              disabled={busy !== null || item.rev === headRev}
              loading={busy === item.id}
              onClick={() => restore(item)}
            >
              Restore
            </Button>
          </li>
        ))}
      </RoomyList>
      {total > items.length && (
        <p className="wb-palette-meta">
          Showing the newest {items.length} of {total}.
        </p>
      )}
    </div>
  );
}
