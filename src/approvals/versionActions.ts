import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { ProposalSummary } from "../ipc/types";
import { buildRevertProposePayload } from "./model";

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** The runtime names the revision it created; `fallback` covers an answer that does not. */
export const revisionOf = (answer: unknown, fallback: number): number =>
  isObj(answer) && typeof answer.rev === "number" ? answer.rev : fallback;

export const proposalIdOf = (answer: unknown): string | null =>
  isObj(answer) && typeof answer.id === "string" && answer.id.trim() ? answer.id : null;

/** Why it couldn't be saved, for a person: a version conflict's own text is for agents. */
export function whyNotSaved(error: unknown): string {
  const { code, message } = parseErrorPayload(error);
  return code === "REVISION_CONFLICT"
    ? "The game changed in the meantime. Look at the latest version, then try again."
    : message;
}

let requestSeq = 1;
export const newRequestId = (prefix: "edit" | "undo") => `${prefix}-${Date.now()}-${requestSeq++}`;

/** The player's own edits and undos are staged too, a moment before they are saved. */
export const stagedByPlayer = (p: ProposalSummary) => /^(edit|undo)-\d+-\d+$/.test(p.request_id);

/** Stored with the original suggestion once an edited version of it was approved instead. */
export const APPROVED_WITH_EDITS = "Approved with edits";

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

/** Commits an edit staged a moment ago, given the runtime's answer to staging it. */
export async function commitEdit(client: StudioClient, projectId: string, staged: unknown) {
  const id = proposalIdOf(staged);
  if (!id)
    throw { code: "INVALID_RESPONSE", message: "Your edit couldn't be prepared. Try again." };
  return commitStaged(client, projectId, id);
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
