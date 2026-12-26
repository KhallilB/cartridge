import { evaluateProposal } from "../../approvals/model";
import { APPROVED_WITH_EDITS, stagedByPlayer } from "../../approvals/versionActions";
import type { ProposalSummary, StudioEvent } from "../../ipc/types";

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** The records in one finished read, whether it asked for one or several, as `kind#id`. */
export function recordsIn(payload: Record<string, unknown>): string[] {
  const { tool, status, result } = payload;
  if (status !== "completed" || !isObj(result)) return [];
  if (tool !== "entity_get" && tool !== "entity_get_batch") return [];
  const records = Array.isArray(result.records) ? result.records : [result.record];
  return records.filter(isObj).map(({ schema_id, id }) => `${schema_id}#${id}`);
}

/** Whether the agent's turn is over, or another one starts. */
export const isTurnEdge = ({ kind, payload }: StudioEvent) =>
  kind === "agent.prompt" ||
  kind === "agent.chat_cleared" ||
  kind === "agent.error" ||
  (kind === "agent.message" && isObj(payload) && payload.done === true);

/**
 * How many records the agent has read in this turn, since it last suggested something.
 * A suggestion counts once it has loaded, so its sheets don't start to leave in between.
 */
export function recordsRead(
  activity: readonly StudioEvent[],
  loaded: readonly ProposalSummary[],
): number {
  const seen = new Set<string>();
  for (const event of activity) {
    const { kind, payload } = event;
    const said = isObj(payload) ? payload : {};
    if (kind === "agent.tool_call") for (const id of recordsIn(said)) seen.add(id);
    const over =
      isTurnEdge(event) ||
      (kind === "proposal.created" && loaded.some((p) => p.id === said.id && !stagedByPlayer(p)));
    if (over) seen.clear();
  }
  return seen.size;
}

export interface Work {
  readonly projectId: string | null;
  readonly headRev: number;
  readonly proposals: readonly ProposalSummary[];
}

export interface SuggestionStory {
  readonly projectId: string | null;
  readonly headRev: number;
  /** Suggestions the player could approve now. */
  readonly offered: readonly string[];
  /** Were on offer and aren't settled. An edited approval saves first and settles the original after. */
  readonly unsettled: readonly string[];
  /** Approvals seen so far. Each one sends a sheet into the cartridge. */
  readonly taken: number;
  /** The version before the last approval, shown until its sheet is in. */
  readonly revBefore: number;
}

export const NO_WORK: SuggestionStory = {
  projectId: null,
  headRev: 0,
  offered: [],
  unsettled: [],
  taken: 0,
  revBefore: 0,
};

const approved = ({ status, reject_reason }: ProposalSummary) =>
  status === "committed" || (status === "rejected" && reject_reason === APPROVED_WITH_EDITS);

/** Compares two project snapshots, because revision events don't name the suggestion they came from. */
export function followSuggestions(story: SuggestionStory, work: Work): SuggestionStory {
  const { projectId, headRev, proposals } = work;
  const offered = proposals
    .filter((p) => !stagedByPlayer(p) && evaluateProposal(p, headRev).eligible)
    .map((p) => p.id);
  const sameProject = story.projectId === projectId;
  const known = sameProject ? story.unsettled : [];
  const took = proposals.some((p) => known.includes(p.id) && approved(p));
  const unsettled = proposals
    .filter((p) => p.status === "pending" && (offered.includes(p.id) || known.includes(p.id)))
    .map((p) => p.id);
  const unchanged =
    sameProject &&
    !took &&
    headRev === story.headRev &&
    `${offered}` === `${story.offered}` &&
    `${unsettled}` === `${story.unsettled}`;
  if (unchanged) return story;
  return {
    projectId,
    headRev,
    offered,
    unsettled,
    taken: story.taken + (took ? 1 : 0),
    revBefore: took ? story.headRev : sameProject ? story.revBefore : headRev,
  };
}
