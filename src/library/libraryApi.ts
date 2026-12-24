import type { StudioClient } from "../ipc/client";
import {
  type ErrorPayload,
  type PagedResult,
  type ParseResult,
  type ProjectListItem,
  type RomLibraryEntry,
  type RomProbeResult,
  type WorkspaceSyncInput,
  parseLibraryProjectListPage,
  parseProjectSnapshot,
  parseRomLibraryPage,
  parseRomProbeResult,
} from "../ipc/contracts";
import { unwrap } from "../project/openProject";

const MAX_LIST_PAGES = 100;

export interface BaseRomGroup {
  readonly baseSha: string;
  readonly shortSha: string;
  readonly title: string;
  readonly layer: number;
  readonly profileId: string | null;
  readonly profileTitle: string | null;
  readonly downgradeReason: string | null;
  readonly latestCreatedAt: number;
  readonly projects: readonly ProjectListItem[];
}

async function fetchAllPages<T>(
  client: StudioClient,
  command: string,
  parser: (raw: unknown) => ParseResult<PagedResult<T>>,
): Promise<readonly T[]> {
  const all: T[] = [];
  let offset = 0;
  for (let page = 0; page < MAX_LIST_PAGES; page += 1) {
    const raw = await client.invokeCommand(command, offset === 0 ? {} : { offset });
    const parsed = unwrap(parser(raw));
    all.push(...parsed.items);
    if (parsed.nextOffset === null) return all;
    if (parsed.nextOffset <= offset) {
      throw {
        code: "INVALID_RESPONSE",
        message: `${command} next_offset did not advance`,
      } satisfies ErrorPayload;
    }
    offset = parsed.nextOffset;
  }
  throw {
    code: "INVALID_RESPONSE",
    message: `${command} exceeded page cap`,
  } satisfies ErrorPayload;
}

export const listLibraryProjects = (client: StudioClient): Promise<readonly ProjectListItem[]> =>
  fetchAllPages(client, "project_list", parseLibraryProjectListPage);

export const listRomLibrary = (client: StudioClient): Promise<readonly RomLibraryEntry[]> =>
  fetchAllPages(client, "rom_library_list", parseRomLibraryPage);

export async function probeRom(
  client: StudioClient,
  source: { readonly rom_path: string } | { readonly base_blob_sha256: string },
): Promise<RomProbeResult> {
  const raw = await client.invokeCommand("rom_probe", { ...source });
  return unwrap(parseRomProbeResult(raw));
}

export async function createProjectFromBase(
  client: StudioClient,
  baseBlobSha256: string,
  title: string,
): Promise<string> {
  const raw = await client.invokeCommand("project_create_from_base", {
    id: crypto.randomUUID(),
    base_blob_sha256: baseBlobSha256,
    title: title.trim(),
  });
  return unwrap(parseProjectSnapshot(raw)).project.id;
}

export async function importNewProject(
  client: StudioClient,
  romPath: string,
  title: string,
): Promise<string> {
  const raw = await client.invokeCommand("project_import", {
    id: crypto.randomUUID(),
    rom_path: romPath,
    title: title.trim(),
  });
  return unwrap(parseProjectSnapshot(raw)).project.id;
}

export async function renameProject(
  client: StudioClient,
  projectId: string,
  title: string,
): Promise<void> {
  await client.invokeCommand("project_rename", { project_id: projectId, title: title.trim() });
}

export async function deleteProject(client: StudioClient, projectId: string): Promise<void> {
  await client.invokeCommand("project_delete", { project_id: projectId });
}

export async function syncWorkspaceState(
  client: StudioClient,
  snapshot: WorkspaceSyncInput,
): Promise<void> {
  await client.invokeCommand("workspace_state_sync", { ...snapshot });
}

export function suggestProjectTitle(baseTitle: string, existingCount: number): string {
  const clean = baseTitle.trim() || "Untitled game";
  return `${clean} — Hack ${existingCount + 1}`;
}

export function groupProjectsByBaseRom(
  projects: readonly ProjectListItem[],
  romLibrary: readonly RomLibraryEntry[],
): readonly BaseRomGroup[] {
  const libBySha = new Map(romLibrary.map((entry) => [entry.base_blob_sha256, entry]));
  const buckets = new Map<string, ProjectListItem[]>();
  for (const project of projects) {
    const list = buckets.get(project.base_blob_sha256) ?? [];
    list.push(project);
    buckets.set(project.base_blob_sha256, list);
  }
  const groups: BaseRomGroup[] = [];
  for (const [baseSha, items] of buckets) {
    items.sort((a, b) => b.created_at - a.created_at || a.title.localeCompare(b.title));
    const entry = libBySha.get(baseSha);
    const sample = items[0];
    const header = entry?.header ?? sample?.header ?? null;
    const title = header?.title.trim() || entry?.profile_title || "Untitled game";
    const latestCreatedAt = Math.max(
      entry?.latest_created_at ?? 0,
      ...items.map((p) => p.created_at),
    );
    groups.push({
      baseSha,
      shortSha: baseSha.slice(0, 8),
      title,
      layer: entry?.layer ?? sample?.layer ?? 1,
      profileId: entry?.profile_id ?? sample?.profile_id ?? null,
      profileTitle: entry?.profile_title ?? sample?.profile_title ?? null,
      downgradeReason: entry?.downgrade_reason ?? sample?.downgrade_reason ?? null,
      latestCreatedAt,
      projects: items,
    });
  }
  return groups.sort(
    (a, b) => b.latestCreatedAt - a.latestCreatedAt || a.title.localeCompare(b.title),
  );
}
