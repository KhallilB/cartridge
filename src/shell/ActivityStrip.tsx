import type { StatusTone } from "@kb.ui/react";
import type { ReactNode } from "react";
import { OLDER_APPROVED, wasReplaced } from "../approvals/model";
import { SUBJECTS, summarize, useSuggestionWords } from "../approvals/suggestionWords";
import { APPROVED_WITH_EDITS, stagedByPlayer } from "../approvals/versionActions";
import type { StudioClient } from "../ipc/client";
import { type StudioEvent, parseProposalList } from "../ipc/contracts";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import type { StudioState } from "../state/studioStore";
import { formatVersionLabel } from "../ui/versionLabel";
import { TOOL_LABELS } from "./ActivityRail";
import { toolOfPane } from "./agentPane";

export interface ActivityStripProps {
  readonly client: StudioClient;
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

const isText = (v: unknown): v is string => typeof v === "string" && v.trim().length > 0;
const POINTER = /^(proposal|undo):/;
const REWIND = /^Rewind to checkpoint: (.+)$/s;

/** Never an ID: those are for agents. */
function wordsFor({ kind, payload }: StudioEvent): string | null {
  if (!isRecord(payload)) return null;
  const { summary, title, pane, label, rev } = payload;
  if (kind === "revision.committed") {
    if (!isText(summary) || POINTER.test(summary)) return null;
    const checkpoint = REWIND.exec(summary)?.[1];
    return checkpoint ? `Restores the checkpoint "${checkpoint}" as a new version` : summary;
  }
  if (isText(summary)) return summary;
  if (isText(title)) return title;
  if (typeof pane === "string") {
    const tool = toolOfPane(pane);
    return tool ? TOOL_LABELS[tool] : pane;
  }
  if (typeof rev !== "number") return null;
  const version = formatVersionLabel(rev);
  return isText(label) ? `${label} · ${version}` : version;
}

/** The suggestion an event is about, by its ID. */
function suggestionIdOf({ kind, payload }: StudioEvent): string | null {
  if (!isRecord(payload)) return null;
  const { id, proposal_id, summary } = payload;
  if (kind === "revision.committed")
    return isText(summary) ? (/^proposal:(.+)$/s.exec(summary)?.[1] ?? null) : null;
  if (!kind.startsWith("proposal.")) return null;
  return isText(proposal_id) ? proposal_id : isText(id) ? id : null;
}

/** An event can arrive before the list that has its suggestion. */
const suggestionsIn = (activity: readonly StudioEvent[]): readonly ProposalSummary[] =>
  activity.flatMap(({ kind, payload }) => {
    const parsed = kind.startsWith("proposal.") ? parseProposalList([payload]) : null;
    return parsed?.ok ? parsed.value : [];
  });

function nameOf(
  { kind, payload }: StudioEvent,
  suggestion: ProposalSummary | undefined,
  replaced: boolean,
): string {
  const isOwn = suggestion !== undefined && stagedByPlayer(suggestion);
  if (kind === "proposal.rejected") {
    if (replaced) return "Replaced";
    if (isOwn) return "Not saved";
    if (suggestion?.reject_reason === APPROVED_WITH_EDITS) return "Approved with your edits";
    if (suggestion?.reject_reason?.startsWith(OLDER_APPROVED)) return "Not used";
  }
  if (kind === "revision.committed" && isRecord(payload) && typeof payload.rev === "number") {
    const version = formatVersionLabel(payload.rev);
    return suggestion && !isOwn ? `Approved, saved as ${version}` : `Saved as ${version}`;
  }
  return EVENT_NAMES[kind] ?? kind;
}

/** What a suggestion changes, in its card's words. */
function SuggestionWords(p: {
  readonly client: StudioClient;
  readonly suggestion: ProposalSummary;
  readonly schemas: readonly EntitySchema[];
}): ReactNode {
  const { client, suggestion, schemas } = p;
  const { project_id } = suggestion;
  const { parsed, edits, subject, words } = useSuggestionWords(
    client,
    project_id,
    suggestion,
    schemas,
  );
  if (words) return words;
  if (!parsed.ok) return "This suggestion can't be read.";
  const { value } = parsed;
  if (value.kind === "byte_patches") return SUBJECTS.byte_patches;
  if (value.kind !== "record_edits") return summarize(value);
  const [edit, ...others] = edits;
  if (!edit || others.length > 0) return subject;
  const fields = schemas.find(({ id }) => id === edit.schemaId)?.fields ?? [];
  const labels = fields.flatMap(({ name, label }) =>
    Object.hasOwn(edit.fields, name) ? label : [],
  );
  return labels.length > 0 ? `${subject}: ${labels.join(", ")}` : subject;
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

const NOTHING = { proposals: [], schemas: [] };
const loadedIn = ({ connection }: StudioState) =>
  connection.status === "ready" ? connection : NOTHING;

/** What the list tells, newest first. A person's own edit is told once it is saved or has failed. */
export function activityRows(state: StudioState) {
  const known = [...suggestionsIn(state.activity), ...loadedIn(state).proposals];
  const suggestions = new Map(known.map((suggestion) => [suggestion.id, suggestion]));
  return state.activity
    .map((event) => {
      const suggestion = suggestions.get(suggestionIdOf(event) ?? "");
      const replaced = suggestion !== undefined && wasReplaced(suggestion, known);
      return { event, suggestion, replaced };
    })
    .filter(
      ({ event, suggestion }) =>
        !(event.kind === "proposal.created" && suggestion && stagedByPlayer(suggestion)),
    )
    .reverse();
}

export function ActivityStrip({ client, state }: ActivityStripProps) {
  const rows = activityRows(state);
  const { schemas } = loadedIn(state);

  return (
    <section className="wb-activity-well" aria-label="Activity">
      {rows.length === 0 ? (
        <p className="wb-empty wb-empty--padded">Nothing has happened yet.</p>
      ) : (
        <ol className="wb-activity-list" aria-label="Activity, newest first">
          {rows.map(({ event, suggestion, replaced }) => {
            const words = suggestion ? (
              <SuggestionWords client={client} suggestion={suggestion} schemas={schemas} />
            ) : (
              wordsFor(event)
            );
            return (
              <li key={event.seq} className="wb-activity-item">
                <span className="wb-seq crt-voice-counts">{formatSeq(event.seq)}</span>
                <span className="wb-kind crt-voice-counts">
                  {nameOf(event, suggestion, replaced)}
                </span>
                {words && (
                  <bdi className={`wb-summary${suggestion ? " crt-one-line" : ""}`}>{words}</bdi>
                )}
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}
