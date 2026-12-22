import type { StudioClient } from "../ipc/client";
import { buildRevertProposePayload } from "./model";

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** The runtime names the revision it created; `fallback` covers an answer that does not. */
export const revisionOf = (answer: unknown, fallback: number): number =>
  isObj(answer) && typeof answer.rev === "number" ? answer.rev : fallback;

export const proposalIdOf = (answer: unknown): string | null =>
  isObj(answer) && typeof answer.id === "string" && answer.id.trim() ? answer.id : null;

let requestSeq = 1;
export const newRequestId = (prefix: string) => `${prefix}-${Date.now()}-${requestSeq++}`;

/** Commits a suggestion staged a moment ago; if that fails, it must not be left waiting. */
export async function commitStaged(client: StudioClient, projectId: string, proposalId: string) {
  const target = { project_id: projectId, proposal_id: proposalId };
  try {
    return await client.invokeCommand("changes_commit", target);
  } catch (error) {
    await client
      .invokeCommand("changes_reject", { ...target, reason: "Could not be saved" })
      .catch(() => {});
    throw error;
  }
}

/** Brings an earlier version back as a new one on top. Returns the new version. */
export async function restoreRevision(
  client: StudioClient,
  projectId: string,
  targetRev: number,
  headRev: number,
): Promise<number> {
  const requestId = newRequestId("undo");
  const staged = await client.invokeCommand(
    "changes_revert_propose",
    buildRevertProposePayload(projectId, requestId, targetRev, headRev),
  );
  const stagedId = proposalIdOf(staged) ?? `prop-revert-${requestId}`;
  const committed = await commitStaged(client, projectId, stagedId);
  return revisionOf(committed, headRev + 1);
}

export async function restoreCheckpoint(
  client: StudioClient,
  projectId: string,
  checkpointId: string,
  headRev: number,
): Promise<number> {
  const answer = await client.invokeCommand("checkpoint_rewind", {
    project_id: projectId,
    checkpoint_id: checkpointId,
  });
  return revisionOf(answer, headRev + 1);
}
