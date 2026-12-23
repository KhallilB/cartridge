import type { ParseResult } from "../ipc/types";
import type { ToolId } from "./layout";

/** The names agents use for each tool. */
const TOOL_BY_PANE: ReadonlyMap<unknown, ToolId> = new Map([
  ["records", "entities"],
  ["map", "map"],
  ["bytes", "bytes"],
  ["changes", "changes"],
  ["checkpoints", "checkpoints"],
]);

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
  const tool = TOOL_BY_PANE.get(pane);
  if (!tool) return invalid;
  if ((entity_type ?? null) === null && (entity_id ?? null) === null)
    return { ok: true, value: { tool, record: null, seq } };
  if (tool !== "entities" || !isId(entity_type) || !isId(entity_id)) return invalid;
  return { ok: true, value: { tool, record: { schemaId: entity_type, entityId: entity_id }, seq } };
}
