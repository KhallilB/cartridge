import { parseCheckpointRecord } from "../ipc/contracts";
import type { CheckpointRecord, ProposalSummary, StudioEvent } from "../ipc/types";

export type ChatItem =
  | {
      readonly kind: "assistant";
      readonly id: string;
      readonly text: string;
      readonly done: boolean;
    }
  | {
      readonly kind: "tool";
      readonly id: string;
      readonly tool: string;
      readonly status: "started" | "completed" | "error";
      readonly message: string | null;
    }
  | { readonly kind: "error"; readonly id: string; readonly code: string; readonly message: string }
  | {
      readonly kind: "proposal";
      readonly id: string;
      readonly proposalId: string;
      readonly proposal: ProposalSummary | null;
    }
  | { readonly kind: "revision"; readonly id: string; readonly rev: number }
  | { readonly kind: "checkpoint"; readonly id: string; readonly checkpoint: CheckpointRecord };

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const asStr = (v: unknown): string | null => (typeof v === "string" ? v : null);
const asRev = (v: unknown): number | null =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? v : null;

export function buildChatTimeline(
  activity: readonly StudioEvent[],
  proposals: readonly ProposalSummary[],
): readonly ChatItem[] {
  const byPropId = new Map<string, ProposalSummary>(proposals.map((p) => [p.id, p]));
  const items: ChatItem[] = [];
  const assistantIndex = new Map<string, number>();
  const toolIndex = new Map<string, number>();

  for (const ev of activity) {
    const p = isObj(ev.payload) ? ev.payload : {};
    switch (ev.kind) {
      case "agent.message": {
        const turnId = asStr(p.turn_id) ?? `ev-${ev.seq}`;
        const done = p.done === true;
        const delta = asStr(p.delta) ?? "";
        const content = asStr(p.content);
        const existingIdx = assistantIndex.get(turnId);
        if (existingIdx !== undefined) {
          const prev = items[existingIdx];
          if (prev?.kind === "assistant") {
            items[existingIdx] = {
              ...prev,
              text: content ?? `${prev.text}${delta}`,
              done,
            };
          }
        } else {
          assistantIndex.set(turnId, items.length);
          items.push({ kind: "assistant", id: `msg-${turnId}`, text: content ?? delta, done });
        }
        break;
      }
      case "agent.tool_call": {
        const callId = asStr(p.call_id) ?? `ev-${ev.seq}`;
        const tool = asStr(p.tool) ?? "tool";
        const rawStatus = asStr(p.status);
        const status = rawStatus === "completed" || rawStatus === "error" ? rawStatus : "started";
        const next: ChatItem = {
          kind: "tool",
          id: `tool-${callId}`,
          tool,
          status,
          message: asStr(p.message),
        };
        const existingIdx = toolIndex.get(callId);
        if (existingIdx !== undefined) items[existingIdx] = next;
        else {
          toolIndex.set(callId, items.length);
          items.push(next);
        }
        break;
      }
      case "agent.error": {
        items.push({
          kind: "error",
          id: `err-${ev.seq}`,
          code: asStr(p.code) ?? "AGENT_ERROR",
          message: asStr(p.message) ?? "Agent turn failed",
        });
        break;
      }
      case "proposal.created": {
        const proposalId = asStr(p.proposal_id) ?? asStr(p.id);
        if (!proposalId) break;
        items.push({
          kind: "proposal",
          id: `prop-${proposalId}`,
          proposalId,
          proposal: byPropId.get(proposalId) ?? null,
        });
        break;
      }
      case "revision.committed": {
        const rev = asRev(p.rev);
        if (rev === null) break;
        items.push({ kind: "revision", id: `rev-${rev}-${ev.seq}`, rev });
        break;
      }
      case "checkpoint.pinned": {
        const parsed = parseCheckpointRecord(ev.payload);
        if (parsed.ok) {
          items.push({
            kind: "checkpoint",
            id: `chk-${parsed.value.id}`,
            checkpoint: parsed.value,
          });
        }
        break;
      }
    }
  }
  return items;
}
