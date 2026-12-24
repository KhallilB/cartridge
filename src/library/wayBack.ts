import type { StudioClient } from "../ipc/client";

export interface WayBack {
  readonly headRev: number;
  /** The newest version that opens. */
  readonly rev: number;
}

/** Null when no version opens, or when the latest one does. */
export async function findWayBack(
  client: StudioClient,
  projectId: string,
): Promise<WayBack | null> {
  const raw = await client.invokeCommand("project_newest_openable", { project_id: projectId });
  if (typeof raw !== "object" || raw === null) return null;
  const { head_rev: headRev, rev } = raw as Record<string, unknown>;
  if (typeof headRev !== "number" || typeof rev !== "number" || rev >= headRev) return null;
  return { headRev, rev };
}
