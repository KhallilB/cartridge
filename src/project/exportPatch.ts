import { save } from "@tauri-apps/plugin-dialog";
import type { StudioClient } from "../ipc/client";
import { type ExportedPatch, type ProjectSummary, parseExportedPatch } from "../ipc/contracts";
import { unwrap } from "./openProject";

/** Resolves to the chosen path, or null when the user cancels. Must confirm before reusing a name. */
export type PickPatchDestination = (suggestedName: string) => Promise<string | null>;

export const pickPatchFile: PickPatchDestination = (suggestedName) =>
  save({
    title: "Export patch",
    defaultPath: suggestedName,
    filters: [{ name: "BPS patch", extensions: ["bps"] }],
  });

export function suggestPatchName({ title, head_rev }: ProjectSummary): string {
  const stem = title
    .replace(/[\\/:*?"<>|\p{Cc}]/gu, "-")
    .replace(/^[.\s]+/, "")
    .trim();
  return `${stem || "patch"} r${head_rev}.bps`;
}

export interface PatchDestination {
  readonly path: string;
  readonly replaceExisting: boolean;
}

/** Linux dialogs can return a name without .bps; the user never agreed to replace the completed one. */
export function patchDestination(picked: string): PatchDestination {
  const complete = /\.bps$/i.test(picked);
  return { path: complete ? picked : `${picked}.bps`, replaceExisting: complete };
}

export async function exportPatch(
  client: StudioClient,
  project: ProjectSummary,
  { path, replaceExisting }: PatchDestination,
): Promise<ExportedPatch> {
  const raw = await client.invokeCommand("patch_export", {
    project_id: project.id,
    base_sha256: project.base_blob_sha256,
    target_rev: project.head_rev,
    dest_handle: path,
    replace_existing: replaceExisting,
  });
  return unwrap(parseExportedPatch(raw));
}
