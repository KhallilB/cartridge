import { describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import {
  parseLibraryProjectListPage,
  parseRomLibraryPage,
  parseRomProbeResult,
} from "../ipc/contracts";
import {
  deleteProject,
  groupProjectsByBaseRom,
  listLibraryProjects,
  listRomLibrary,
  renameProject,
  suggestProjectTitle,
  syncWorkspaceState,
} from "./libraryApi";

const SHA_A = "aa".repeat(32);
const SHA_B = "bb".repeat(32);

const HEADER_A = {
  platform_id: "gba",
  title: "CLEAN_HB_A",
  game_code: "CHA0",
  maker_code: "00",
  version: 0,
  header_checksum_valid: true,
  rom_size: 16384,
  sha256: SHA_A,
};

const HEADER_B = {
  platform_id: "gba",
  title: "CLEAN_HB_B",
  game_code: "CHB0",
  maker_code: "00",
  version: 1,
  header_checksum_valid: true,
  rom_size: 32768,
  sha256: SHA_B,
};

describe("library IPC parsers", () => {
  it("parses valid library project list pages and fails closed on invalid items", () => {
    const valid = parseLibraryProjectListPage({
      items: [
        {
          id: "p1",
          title: "Hack One",
          base_blob_sha256: SHA_A,
          head_rev: 2,
          created_at: 100,
          header: HEADER_A,
          layer: 2,
          profile_id: "hb-profile",
          profile_title: "Homebrew v1",
          downgrade_reason: null,
        },
      ],
      total: 1,
      offset: 0,
      limit: 50,
      truncated: false,
      next_offset: null,
    });
    expect(valid.ok).toBe(true);
    if (valid.ok) {
      expect(valid.value.items[0]?.layer).toBe(2);
      expect(valid.value.items[0]?.profile_id).toBe("hb-profile");
    }

    expect(parseLibraryProjectListPage({ items: [{ id: "" }], next_offset: null }).ok).toBe(false);
    expect(
      parseLibraryProjectListPage({
        items: [
          {
            id: "p1",
            title: "Bad Layer",
            base_blob_sha256: SHA_A,
            head_rev: 0,
            created_at: 1,
            layer: 9,
          },
        ],
      }).ok,
    ).toBe(false);
  });

  it("parses valid rom_library_list pages and rejects malformed entries", () => {
    const valid = parseRomLibraryPage({
      items: [
        {
          base_blob_sha256: SHA_A,
          project_count: 2,
          latest_created_at: 200,
          header: HEADER_A,
          layer: 1,
          profile_id: null,
          profile_title: null,
          downgrade_reason: "no profile matched",
        },
      ],
      next_offset: null,
    });
    expect(valid.ok).toBe(true);
    if (valid.ok) {
      expect(valid.value.items[0]?.project_count).toBe(2);
      expect(valid.value.items[0]?.downgrade_reason).toBe("no profile matched");
    }
    expect(parseRomLibraryPage({ items: [{ base_blob_sha256: "" }] }).ok).toBe(false);
  });

  it("parses valid rom_probe results and rejects invalid capabilities", () => {
    const valid = parseRomProbeResult({
      header: HEADER_A,
      layer: 2,
      profile_id: "hb-profile",
      profile_title: "Homebrew v1",
      downgrade_reason: null,
      capabilities: [{ kind: "entity_read", available: true, reason: null }],
    });
    expect(valid.ok).toBe(true);
    expect(
      parseRomProbeResult({
        header: HEADER_A,
        layer: 1,
        profile_id: null,
        profile_title: null,
        downgrade_reason: "unknown",
        capabilities: [{ kind: "bogus", available: true, reason: null }],
      }).ok,
    ).toBe(false);
  });
});

describe("groupProjectsByBaseRom & helpers", () => {
  it("groups multiple projects under their shared base ROM and orders newest group first", () => {
    const groups = groupProjectsByBaseRom(
      [
        {
          id: "p1",
          title: "Alpha Hack 1",
          base_blob_sha256: SHA_A,
          head_rev: 1,
          created_at: 100,
          header: HEADER_A,
          layer: 2,
          profile_id: "hb-a",
          profile_title: "Homebrew A",
          downgrade_reason: null,
        },
        {
          id: "p2",
          title: "Beta Hack 1",
          base_blob_sha256: SHA_B,
          head_rev: 0,
          created_at: 200,
          header: HEADER_B,
          layer: 1,
          profile_id: null,
          profile_title: null,
          downgrade_reason: "no profile matched",
        },
        {
          id: "p3",
          title: "Alpha Hack 2",
          base_blob_sha256: SHA_A,
          head_rev: 4,
          created_at: 300,
          header: HEADER_A,
          layer: 2,
          profile_id: "hb-a",
          profile_title: "Homebrew A",
          downgrade_reason: null,
        },
      ],
      [
        {
          base_blob_sha256: SHA_A,
          project_count: 2,
          latest_created_at: 300,
          header: HEADER_A,
          layer: 2,
          profile_id: "hb-a",
          profile_title: "Homebrew A",
          downgrade_reason: null,
        },
        {
          base_blob_sha256: SHA_B,
          project_count: 1,
          latest_created_at: 200,
          header: HEADER_B,
          layer: 1,
          profile_id: null,
          profile_title: null,
          downgrade_reason: "no profile matched",
        },
      ],
    );

    expect(groups.map((g) => g.baseSha)).toEqual([SHA_A, SHA_B]);
    expect(groups[0]?.shortSha).toBe(SHA_A.slice(0, 8));
    expect(groups[0]?.title).toBe("CLEAN_HB_A");
    expect(groups[0]?.projects.map((p) => p.id)).toEqual(["p3", "p1"]);
    expect(groups[1]?.layer).toBe(1);
    expect(groups[1]?.downgradeReason).toBe("no profile matched");
  });

  it("suggests clean sequential project titles", () => {
    expect(suggestProjectTitle("CLEAN_HB_A", 0)).toBe("CLEAN_HB_A — Hack 1");
    expect(suggestProjectTitle("CLEAN_HB_A", 2)).toBe("CLEAN_HB_A — Hack 3");
    expect(suggestProjectTitle("   ", 0)).toBe("Untitled game — Hack 1");
  });

  it("paginates project_list and rom_library_list and forwards mutations through command_invoke", async () => {
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "project_list") {
        return params.offset
          ? { items: [], next_offset: null }
          : {
              items: [
                {
                  id: "p1",
                  title: "One",
                  base_blob_sha256: SHA_A,
                  head_rev: 0,
                  created_at: 10,
                  header: HEADER_A,
                  layer: 1,
                  profile_id: null,
                  profile_title: null,
                  downgrade_reason: "none",
                },
              ],
              next_offset: 1,
            };
      }
      if (name === "rom_library_list") {
        return {
          items: [
            {
              base_blob_sha256: SHA_A,
              project_count: 1,
              latest_created_at: 10,
              header: HEADER_A,
              layer: 1,
              profile_id: null,
              profile_title: null,
              downgrade_reason: "none",
            },
          ],
          next_offset: null,
        };
      }
      if (name === "project_rename") {
        return {
          id: params.project_id,
          title: params.title,
          base_blob_sha256: SHA_A,
          head_rev: 0,
          created_at: 10,
        };
      }
      if (name === "project_delete") {
        return { deleted_project_id: params.project_id, base_blob_sha256: SHA_A };
      }
      return { ok: true };
    });
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      invokeCommand,
      subscribeStudioEvents: () => () => {},
    };

    const projects = await listLibraryProjects(client);
    expect(projects).toHaveLength(1);
    const library = await listRomLibrary(client);
    expect(library).toHaveLength(1);
    await renameProject(client, "p1", "Renamed");
    await deleteProject(client, "p1");
    await syncWorkspaceState(client, {
      active_project_id: "p1",
      active_pane: "inspector",
      selected_entity: null,
      emulator_status: null,
      human_takeover: true,
    });

    expect(invokeCommand).toHaveBeenCalledWith("project_rename", {
      project_id: "p1",
      title: "Renamed",
    });
    expect(invokeCommand).toHaveBeenCalledWith("project_delete", { project_id: "p1" });
    expect(invokeCommand).toHaveBeenCalledWith("workspace_state_sync", {
      active_project_id: "p1",
      active_pane: "inspector",
      selected_entity: null,
      emulator_status: null,
      human_takeover: true,
    });
  });
});
