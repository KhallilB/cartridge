import type { StudioEvent } from "../ipc/contracts";
import type { StudioState } from "../state/studioStore";
import { Badge, type BadgeTone, EmptyState, PanelHeader } from "../ui/primitives";

export interface ActivityStripProps {
  readonly state: StudioState;
}

function formatSeq(seq: number): string {
  return `#${String(seq).padStart(4, "0")}`;
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function summarizeEvent(event: StudioEvent): string {
  if (isRecord(event.payload)) {
    const rec = event.payload;
    if (typeof rec.summary === "string" && rec.summary.trim().length > 0) {
      return rec.summary;
    }
    if (typeof rec.title === "string" && rec.title.trim().length > 0) {
      return rec.title;
    }
    if (typeof rec.rev === "number") {
      return `Revision ${rec.rev}`;
    }
    if (typeof rec.id === "string" && rec.id.trim().length > 0) {
      return `ID ${rec.id}`;
    }
  }
  return event.project_id;
}

function streamStatusLabel(state: StudioState): { text: string; tone: BadgeTone } {
  if (state.streamError) {
    return { text: `ERR: ${state.streamError.code}`, tone: "err" };
  }
  if (state.connection.status === "ready" && state.connection.resyncing) {
    return { text: "SYNCING", tone: "warn" };
  }
  if (state.connection.status === "ready") {
    return { text: state.mode === "tauri" ? "LIVE" : "PREVIEW", tone: "ok" };
  }
  if (state.connection.status === "error") {
    return { text: "OFFLINE", tone: "err" };
  }
  return { text: "IDLE", tone: "warn" };
}

export function ActivityStrip({ state }: ActivityStripProps) {
  const status = streamStatusLabel(state);
  const ordered = [...state.activity].reverse();

  return (
    <section className="wb-activity-well" aria-label="Activity Strip">
      <PanelHeader
        title="Activity"
        trailing={
          <Badge tone={status.tone} aria-live="polite">
            {status.text} · seq {state.lastSeq}
          </Badge>
        }
      />
      {ordered.length === 0 ? (
        <EmptyState message="No studio events yet." />
      ) : (
        <ol className="wb-activity-list" aria-label="Studio events">
          {ordered.map((event) => (
            <li key={event.seq} className="wb-activity-item">
              <span className="wb-seq">{formatSeq(event.seq)}</span>
              <span className="wb-kind">{event.kind}</span>
              <span className="wb-summary">{summarizeEvent(event)}</span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
