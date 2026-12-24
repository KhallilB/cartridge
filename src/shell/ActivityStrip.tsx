import type { StatusTone } from "@kb.ui/react";
import { parseProposalPayload, whatChangesIn } from "../approvals/model";
import type { StudioEvent } from "../ipc/contracts";
import type { StudioState } from "../state/studioStore";
import { formatVersionLabel } from "../ui/versionLabel";
import { TOOL_LABELS } from "./ActivityRail";
import { toolOfPane } from "./agentPane";

export interface ActivityStripProps {
  readonly state: StudioState;
}

const EVENT_NAMES: Readonly<Record<string, string>> = {
  "project.created": "Project added",
  "project.opened": "Project opened",
  "project.renamed": "Project renamed",
  "project.deleted": "Project removed",
  "proposal.created": "Suggestion",
  "proposal.rejected": "Rejected",
  "revision.committed": "Saved",
  "checkpoint.pinned": "Checkpoint",
  "emu.reloaded": "Game loaded",
  "agent.prompt": "You",
  "agent.message": "Agent",
  "agent.tool_call": "Agent tool",
  "agent.focus": "Agent opened",
  "ui.navigate": "Agent opened",
  "agent.error": "Agent error",
  "agent.chat_cleared": "New chat",
};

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
    if (typeof rec.patch_json === "string") {
      const words = whatChangesIn(parseProposalPayload(rec.patch_json));
      if (words) return words;
    }
    if (typeof rec.pane === "string") {
      const tool = toolOfPane(rec.pane);
      return tool ? TOOL_LABELS[tool] : rec.pane;
    }
    if (typeof rec.rev === "number") {
      return formatVersionLabel(rec.rev);
    }
    if (typeof rec.id === "string" && rec.id.trim().length > 0) {
      return `ID ${rec.id}`;
    }
  }
  return event.project_id;
}

export function streamStatusLabel(state: StudioState): { text: string; tone: StatusTone } {
  if (state.streamError) {
    return { text: "Not up to date", tone: "blocked" };
  }
  if (state.connection.status === "ready" && state.connection.resyncing) {
    return { text: "Refreshing", tone: "running" };
  }
  if (state.connection.status === "ready") {
    return { text: state.mode === "tauri" ? "Connected" : "Preview", tone: "success" };
  }
  if (state.connection.status === "error") {
    return { text: "Not connected", tone: "blocked" };
  }
  return {
    text: state.connection.status === "loading" ? "Opening" : "No project",
    tone: "warning",
  };
}

export function ActivityStrip({ state }: ActivityStripProps) {
  const ordered = [...state.activity].reverse();

  return (
    <section className="wb-activity-well" aria-label="Activity">
      {ordered.length === 0 ? (
        <p className="wb-empty wb-empty--padded">Nothing has happened yet.</p>
      ) : (
        <ol className="wb-activity-list" aria-label="Activity, newest first">
          {ordered.map((event) => (
            <li key={event.seq} className="wb-activity-item">
              <span className="wb-seq crt-voice-counts">{formatSeq(event.seq)}</span>
              <span className="wb-kind crt-voice-counts">
                {EVENT_NAMES[event.kind] ?? event.kind}
              </span>
              <span
                className={`wb-summary${event.kind.startsWith("proposal.") ? " crt-one-line" : ""}`}
              >
                {summarizeEvent(event)}
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
