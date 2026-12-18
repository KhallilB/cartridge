import { open } from "@tauri-apps/plugin-dialog";
import type { StudioClient } from "../ipc/client";
import {
  type ErrorPayload,
  type ParseResult,
  type ProjectSummary,
  parseErrorPayload,
  parseProjectList,
  parseProjectSnapshot,
} from "../ipc/contracts";

/** Resolves to the chosen path, or null when the user cancels. */
export type PickRom = () => Promise<string | null>;

export const pickRomFile: PickRom = () =>
  open({
    multiple: false,
    directory: false,
    title: "Open a ROM",
    filters: [{ name: "Game Boy Advance ROM", extensions: ["gba", "GBA"] }],
  });

export function unwrap<T>(parsed: ParseResult<T>): T {
  if (!parsed.ok) {
    throw { code: "INVALID_RESPONSE", message: parsed.error } satisfies ErrorPayload;
  }
  return parsed.value;
}

/** Strips the runtime's error-class prefix, which means nothing to a reader. */
export const failureReason = (err: unknown) =>
  parseErrorPayload(err).message.replace(/^(invalid (params|input)|io): /, "");

export async function listProjects(client: StudioClient): Promise<readonly ProjectSummary[]> {
  return unwrap(parseProjectList(await client.invokeCommand("project_list", {})));
}

export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** Titles the project by file name: every hack of one game shares a ROM header title. */
export async function importRom(client: StudioClient, romPath: string): Promise<string> {
  const title = fileName(romPath)
    .replace(/\.gba$/i, "")
    .trim();
  const raw = await client.invokeCommand("project_import", {
    id: crypto.randomUUID(),
    rom_path: romPath,
    ...(title && { title }),
  });
  return unwrap(parseProjectSnapshot(raw)).project.id;
}

export async function reopenProject(client: StudioClient, projectId: string): Promise<string> {
  const raw = await client.invokeCommand("project_open", { project_id: projectId });
  return unwrap(parseProjectSnapshot(raw)).project.id;
}
