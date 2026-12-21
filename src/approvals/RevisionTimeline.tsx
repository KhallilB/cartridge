import { Button, Callout } from "@kb.ui/react";
import { useState } from "react";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import { CoreSample } from "../ui/cartridge/CoreSample";
import { type RevisionEntry, computeCoreSampleRidges } from "../ui/cartridge/geometry";
import { DEFAULT_SCHEME_ID, type SchemeId } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import { buildRevertProposePayload } from "./model";
import "./timeline.css";

const MAX_TIMELINE_ROWS = 12;

export interface RevisionTimelineProps {
  readonly projectId: string;
  readonly headRev: number;
  readonly client: StudioClient;
  readonly scheme?: SchemeId;
  readonly onCompareRevision: (rev: number) => void;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeUndo?: (run: () => void) => void;
  readonly onNotify?: (notice: InspectorNotice) => void;
}

let revertSeq = 1;

export function RevisionTimeline({
  projectId,
  headRev,
  client,
  scheme = DEFAULT_SCHEME_ID,
  onCompareRevision,
  onCommitted,
  onBeforeUndo = (run) => run(),
  onNotify,
}: RevisionTimelineProps) {
  const [undoingRev, setUndoingRev] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  if (headRev === 0) {
    return <p className="wb-empty">Nothing has changed yet. Original is the unmodified game.</p>;
  }

  const entries: RevisionEntry[] = Array.from({ length: headRev }, (_, i) => ({
    id: `r${i + 1}`,
    index: i,
    provenance: "unknown",
  }));
  const ridges = computeCoreSampleRidges(entries, scheme);

  const startRev = Math.max(0, headRev - MAX_TIMELINE_ROWS + 1);
  const visibleRevs = Array.from({ length: headRev - startRev + 1 }, (_, i) => headRev - i);
  if (startRev > 0) visibleRevs.push(0);

  const handleUndo = async (targetRev: number) => {
    if (undoingRev !== null) return;
    setError(null);
    setUndoingRev(targetRev);
    const reqId = `undo-${Date.now()}-${revertSeq++}`;
    try {
      const staged = await client.invokeCommand(
        "changes_revert_propose",
        buildRevertProposePayload(projectId, reqId, targetRev, headRev),
      );
      const proposalId =
        typeof staged === "object" &&
        staged !== null &&
        "id" in staged &&
        typeof staged.id === "string" &&
        staged.id.trim()
          ? staged.id
          : `prop-revert-${reqId}`;
      const committed = await client.invokeCommand("changes_commit", {
        project_id: projectId,
        proposal_id: proposalId,
      });
      const nextRev =
        typeof committed === "object" &&
        committed !== null &&
        "rev" in committed &&
        typeof committed.rev === "number"
          ? committed.rev
          : headRev + 1;
      await onCommitted?.(nextRev);
      onNotify?.({
        title: "Version restored",
        description: `Back to ${formatVersionLabel(targetRev)}, saved as ${formatVersionLabel(nextRev)}`,
        type: "success",
      });
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setUndoingRev(null);
    }
  };

  return (
    <section aria-label="Revision timeline">
      {error && (
        <Callout tone="danger" role="alert" title="Restore failed" icon="ERR">
          {error}
        </Callout>
      )}
      <div className="crt-timeline">
        <CoreSample side="left" ridges={ridges} showFineDetail />
        <ol className="crt-timeline-list">
          {visibleRevs.map((rev) => {
            const ver = formatVersionLabel(rev);
            const label = rev === headRev ? `${ver} · current` : ver;
            return (
              <li key={rev} className="crt-timeline-row">
                <span className="crt-voice-counts">{label}</span>
                {rev < headRev && (
                  <div className="crt-inspector-buttons">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      aria-label={`Compare ${ver}`}
                      onClick={() => onCompareRevision(rev)}
                    >
                      Compare
                    </Button>
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      aria-label={`Revert to ${ver}`}
                      disabled={undoingRev !== null}
                      loading={undoingRev === rev}
                      onClick={() => onBeforeUndo(() => void handleUndo(rev))}
                    >
                      Revert to {ver}
                    </Button>
                  </div>
                )}
              </li>
            );
          })}
        </ol>
      </div>
    </section>
  );
}
