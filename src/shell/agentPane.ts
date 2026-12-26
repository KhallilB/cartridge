import { type AgentFocus, parseAgentFocusPayload } from "../approvals/model";
import type { ParseResult, StudioEvent } from "../ipc/types";
import { TOOL_IDS, type ToolId } from "./layout";

/** The name agents use for each tool. */
export const PANE_NAMES: Readonly<Record<ToolId, string>> = {
  entities: "records",
  map: "map",
  bytes: "bytes",
  changes: "changes",
  checkpoints: "checkpoints",
};

export const toolOfPane = (pane: unknown): ToolId | undefined =>
  TOOL_IDS.find((tool) => PANE_NAMES[tool] === pane);

/** Where an agent asked to go. */
export interface AgentPane {
  readonly tool: ToolId;
  readonly record: { readonly schemaId: string; readonly entityId: string } | null;
  readonly seq: number;
}

const isId = (v: unknown): v is string => typeof v === "string" && v.trim().length > 0;

export function parseAgentPane(raw: unknown, seq: number): ParseResult<AgentPane> {
  const invalid = { ok: false, error: "invalid ui.navigate payload" } as const;
  if (typeof raw !== "object" || raw === null) return invalid;
  const { pane, entity_type, entity_id } = raw as Readonly<Record<string, unknown>>;
  const tool = toolOfPane(pane);
  if (!tool) return invalid;
  if ((entity_type ?? null) === null && (entity_id ?? null) === null)
    return { ok: true, value: { tool, record: null, seq } };
  if (tool !== "entities" || !isId(entity_type) || !isId(entity_id)) return invalid;
  return { ok: true, value: { tool, record: { schemaId: entity_type, entityId: entity_id }, seq } };
}

/** What the agent did last to show the person something. */
export type AgentStep =
  | { readonly kind: "focus"; readonly focus: AgentFocus }
  | { readonly kind: "pane"; readonly pane: AgentPane };

/** Whether what the agent showed before this is over. The end of its answer still leaves it. */
export const isFreshStart = ({ kind }: StudioEvent) =>
  kind === "agent.prompt" || kind === "agent.chat_cleared";

/** Also what couldn't open at once. Null when it showed nothing since your last message. */
export function lastAgentStep(activity: readonly StudioEvent[]): AgentStep | null {
  for (let i = activity.length - 1; i >= 0; i--) {
    const event = activity[i];
    if (!event || isFreshStart(event)) return null;
    const { kind, payload, seq } = event;
    if (kind === "agent.focus") {
      const focus = parseAgentFocusPayload(payload, seq, event.timestamp_ms);
      if (focus.ok) return { kind: "focus", focus: focus.value };
    } else if (kind === "ui.navigate") {
      const pane = parseAgentPane(payload, seq);
      if (pane.ok) return { kind: "pane", pane: pane.value };
    }
  }
  return null;
}
