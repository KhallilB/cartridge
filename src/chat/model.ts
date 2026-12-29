import { parseCheckpointRecord } from "../ipc/contracts";
import type { CheckpointRecord, ProposalSummary, StudioEvent } from "../ipc/types";

export const TURN_CANCELLED = "TURN_CANCELLED";

export type ChatItem =
  | { readonly kind: "prompt"; readonly id: string; readonly text: string }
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
      /** `unconfirmed` means the turn ended without word of how this went. */
      readonly status: "started" | "completed" | "error" | "stopped" | "unconfirmed";
      readonly message: string | null;
      /** What the command answered, once it has. */
      readonly result?: unknown;
    }
  | { readonly kind: "stopped"; readonly id: string; readonly chatEnded?: true }
  | {
      readonly kind: "error";
      readonly id: string;
      readonly code: string;
      readonly message: string;
      /** The agent's program ended, and the conversation with it. */
      readonly chatEnded?: true;
    }
  | {
      readonly kind: "proposal";
      readonly id: string;
      readonly proposalId: string;
      readonly proposal: ProposalSummary | null;
    }
  | { readonly kind: "revision"; readonly id: string; readonly rev: number }
  | { readonly kind: "checkpoint"; readonly id: string; readonly checkpoint: CheckpointRecord };

type ToolStatus = Extract<ChatItem, { kind: "tool" }>["status"];

const CONVERSATION: ReadonlySet<ChatItem["kind"]> = new Set([
  "prompt",
  "assistant",
  "tool",
  "stopped",
  "error",
]);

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
  let items: ChatItem[] = [];
  const assistantIndex = new Map<string, number>();
  const openTools = new Map<string, number[]>();
  const seenTurns = new Set<string>();
  const clearedTurns = new Set<string>();

  const closeTools = (turnId: string, status: ToolStatus, message: string | null) => {
    const prefix = `${turnId}\0`;
    for (const [key, queue] of openTools) {
      if (!key.startsWith(prefix)) continue;
      for (const idx of queue) {
        const prev = items[idx];
        if (prev?.kind === "tool") items[idx] = { ...prev, status, message };
      }
      openTools.delete(key);
    }
  };

  const closeAssistant = (turnId: string) => {
    const idx = assistantIndex.get(turnId);
    if (idx === undefined) return;
    const prev = items[idx];
    if (prev?.kind === "assistant" && !prev.done) items[idx] = { ...prev, done: true };
    assistantIndex.delete(turnId);
  };

  for (const ev of activity) {
    const p = isObj(ev.payload) ? ev.payload : {};
    const evTurn = asStr(p.turn_id);
    if (evTurn !== null) {
      // A cleared turn can still deliver a last event or two.
      if (clearedTurns.has(evTurn)) continue;
      seenTurns.add(evTurn);
    }
    switch (ev.kind) {
      case "agent.prompt": {
        const text = asStr(p.text);
        if (text) items.push({ kind: "prompt", id: `prompt-${evTurn ?? ev.seq}`, text });
        break;
      }
      case "agent.chat_cleared": {
        for (const turn of seenTurns) clearedTurns.add(turn);
        items = items.filter((item) => !CONVERSATION.has(item.kind));
        assistantIndex.clear();
        openTools.clear();
        break;
      }
      case "agent.message": {
        const turnId = asStr(p.turn_id) ?? `ev-${ev.seq}`;
        const done = p.done === true;
        const delta = asStr(p.delta) ?? "";
        const content = asStr(p.content);
        const existingIdx = assistantIndex.get(turnId);
        if (existingIdx !== undefined) {
          const prev = items[existingIdx];
          if (prev?.kind === "assistant") {
            items[existingIdx] = { ...prev, text: content ?? `${prev.text}${delta}`, done };
          }
        } else {
          assistantIndex.set(turnId, items.length);
          items.push({
            kind: "assistant",
            id: `msg-${turnId}-${ev.seq}`,
            text: content ?? delta,
            done,
          });
        }
        if (done) {
          assistantIndex.delete(turnId);
          // A burst of events can drop the end of a call; the reply only comes after all have ended.
          closeTools(turnId, "unconfirmed", null);
        }
        break;
      }
      case "agent.tool_call": {
        const turnId = asStr(p.turn_id) ?? `ev-${ev.seq}`;
        const callId = asStr(p.call_id) ?? `ev-${ev.seq}`;
        const tool = asStr(p.tool) ?? "tool";
        const rawStatus = asStr(p.status);
        const status = rawStatus === "completed" || rawStatus === "error" ? rawStatus : "started";
        closeAssistant(turnId);
        const key = `${turnId}\0${callId}\0${tool}`;
        const queue = openTools.get(key);
        if (status === "started") {
          const idx = items.length;
          items.push({
            kind: "tool",
            id: `tool-${ev.seq}`,
            tool,
            status,
            message: asStr(p.message),
          });
          if (queue) queue.push(idx);
          else openTools.set(key, [idx]);
        } else {
          const openIdx = queue?.shift();
          if (openIdx !== undefined) {
            const prev = items[openIdx];
            if (prev?.kind === "tool") {
              items[openIdx] = { ...prev, status, message: asStr(p.message), result: p.result };
            }
          } else {
            items.push({
              kind: "tool",
              id: `tool-${ev.seq}`,
              tool,
              status,
              message: asStr(p.message),
              result: p.result,
            });
          }
        }
        break;
      }
      case "agent.error": {
        const turnId = evTurn;
        const stopped = p.code === TURN_CANCELLED;
        const message = asStr(p.message) ?? "No reason was given";
        const ended = p.chat_ended === true && ({ chatEnded: true } as const);
        if (turnId) {
          closeAssistant(turnId);
          closeTools(turnId, stopped ? "stopped" : "error", stopped ? null : message);
        }
        if (stopped) {
          items.push({ kind: "stopped", id: `stop-${ev.seq}`, ...ended });
          break;
        }
        items.push({
          kind: "error",
          id: `err-${ev.seq}`,
          code: asStr(p.code) ?? "AGENT_ERROR",
          message,
          ...ended,
        });
        break;
      }
      case "proposal.created": {
        const proposalId = asStr(p.proposal_id) ?? asStr(p.id);
        if (!proposalId) break;
        items.push({
          kind: "proposal",
          id: suggestionId(proposalId),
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

/** What each suggestion follows: its own event, another item, or null at the top. */
export type SuggestionPlaces = ReadonlyMap<string, string | null>;

const suggestionId = (proposalId: string) => `prop-${proposalId}`;

/** Gives each suggestion on show a place it keeps. `places` is null when the chat opens. */
export function placeSuggestions(
  places: SuggestionPlaces | null,
  live: readonly ChatItem[],
  proposals: readonly ProposalSummary[],
): SuggestionPlaces {
  const next = new Map(places);
  const add = (id: string, after: string | null) => {
    if (!next.has(id)) next.set(id, after);
  };
  for (const item of live) if (item.kind === "proposal") add(item.proposalId, item.id);
  // One without an event came after all there is, unless it was waiting already.
  const last = (places && live.at(-1)?.id) ?? null;
  for (const { id, status } of proposals) if (status === "pending") add(id, last);
  return places?.size === next.size ? places : next;
}

/** The live items, with each suggestion once and in its place. */
export function withSuggestions(
  live: readonly ChatItem[],
  proposals: readonly ProposalSummary[],
  places: SuggestionPlaces,
): readonly ChatItem[] {
  const byId = new Map(proposals.map((proposal) => [proposal.id, proposal]));
  const ids = new Set(live.map((item) => item.id));
  const top: ChatItem[] = [];
  const after = new Map<string, ChatItem[]>();
  const moved = new Set<string>();
  for (const [proposalId, place] of places) {
    const id = suggestionId(proposalId);
    const proposal = byId.get(proposalId);
    if (!proposal || (place === id && ids.has(id))) continue;
    moved.add(id);
    const item = { kind: "proposal", id, proposalId, proposal } as const;
    if (place === null || !ids.has(place)) top.push(item);
    else after.set(place, [...(after.get(place) ?? []), item]);
  }
  const rest = live.flatMap((item) => [
    ...(moved.has(item.id) ? [] : [item]),
    ...(after.get(item.id) ?? []),
  ]);
  return [...top, ...rest];
}
