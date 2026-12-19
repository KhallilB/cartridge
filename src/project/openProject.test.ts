import { open } from "@tauri-apps/plugin-dialog";
import { describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { listProjects, pickRomFile } from "./openProject";

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
}));

const project = (id: string) => ({
  id,
  title: `Project ${id}`,
  base_blob_sha256: "a".repeat(64),
  head_rev: 0,
  created_at: 100,
});

function mockClient(invokeCommand: StudioClient["invokeCommand"]): StudioClient {
  return { invokeCommand } as unknown as StudioClient;
}

describe("pickRomFile", () => {
  it("allows both lowercase and uppercase GBA file extensions", async () => {
    await pickRomFile();
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({
        filters: [expect.objectContaining({ extensions: expect.arrayContaining(["gba", "GBA"]) })],
      }),
    );
  });
});

describe("listProjects", () => {
  it("follows next_offset across multiple pages and concatenates all projects", async () => {
    const invoke = vi
      .fn()
      .mockResolvedValueOnce({ items: [project("p1"), project("p2")], next_offset: 2 })
      .mockResolvedValueOnce({ items: [project("p3")], next_offset: null });
    const rows = await listProjects(mockClient(invoke));
    expect(rows.map((p) => p.id)).toEqual(["p1", "p2", "p3"]);
    expect(invoke.mock.calls).toEqual([
      ["project_list", {}],
      ["project_list", { offset: 2 }],
    ]);
  });

  it("fails closed when a server returns a non-advancing next_offset", async () => {
    const invoke = vi.fn().mockResolvedValueOnce({ items: [project("p1")], next_offset: 0 });
    await expect(listProjects(mockClient(invoke))).rejects.toMatchObject({
      code: "INVALID_RESPONSE",
    });
  });
});
