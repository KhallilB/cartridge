import { Button } from "@kb.ui/react";
import { useState } from "react";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import type { StudioClient } from "../ipc/client";
import { RoomyList } from "../ui/RoomyList";
import { SlimAlert } from "../ui/SlimAlert";
import { CoreSample } from "../ui/cartridge/CoreSample";
import { type RevisionEntry, computeCoreSampleRidges } from "../ui/cartridge/geometry";
import { DEFAULT_SCHEME_ID, type SchemeId } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import { VersionLine } from "./VersionLine";
import type { VersionNames } from "./useVersionNames";
import { restoreRevision, whyNotSaved } from "./versionActions";
import "./timeline.css";

const MAX_TIMELINE_ROWS = 12;

export interface RevisionTimelineProps {
  readonly projectId: string;
  readonly headRev: number;
  readonly client: StudioClient;
  readonly names: VersionNames;
  readonly scheme?: SchemeId;
  readonly onCompareRevision: (rev: number) => void;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeRestore?: (run: () => void, version: number) => void;
  readonly onNotify?: (notice: InspectorNotice) => void;
}

export function RevisionTimeline({
  projectId,
  headRev,
  client,
  names,
  scheme = DEFAULT_SCHEME_ID,
  onCompareRevision,
  onCommitted,
  onBeforeRestore = (run) => run(),
  onNotify,
}: RevisionTimelineProps) {
  const [restoringRev, setRestoringRev] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  if (headRev === 0) {
    return <p className="wb-empty">Nothing has changed yet. This is the original game.</p>;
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

  const restore = async (targetRev: number) => {
    if (restoringRev !== null) return;
    setError(null);
    setRestoringRev(targetRev);
    try {
      const nextRev = await restoreRevision(client, projectId, targetRev, headRev);
      await onCommitted?.(nextRev);
      onNotify?.({
        title: "Version restored",
        description: `${formatVersionLabel(targetRev)} is now saved as ${formatVersionLabel(nextRev)}.`,
        type: "success",
      });
    } catch (err) {
      setError(whyNotSaved(err));
    } finally {
      setRestoringRev(null);
    }
  };

  return (
    <section aria-label="Versions">
      {error && (
        <SlimAlert tone="danger" title="Not restored.">
          {error}
        </SlimAlert>
      )}
      <div className="crt-timeline">
        <CoreSample side="left" ridges={ridges} showFineDetail />
        <RoomyList className="crt-timeline-list">
          {visibleRevs.map((rev) => {
            const ver = formatVersionLabel(rev);
            return (
              <li key={rev} className="crt-timeline-row">
                <VersionLine rev={rev} names={names} isCurrent={rev === headRev} />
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
                      aria-label={`Restore ${ver}`}
                      disabled={restoringRev !== null}
                      loading={restoringRev === rev}
                      onClick={() => onBeforeRestore(() => void restore(rev), rev)}
                    >
                      Restore
                    </Button>
                  </div>
                )}
              </li>
            );
          })}
        </RoomyList>
      </div>
    </section>
  );
}
