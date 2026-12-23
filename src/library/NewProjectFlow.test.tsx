// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { NewProjectFlow } from "./NewProjectFlow";

afterEach(cleanup);

const SHA_A = "aa".repeat(32);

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

function setup(options: {
  library?: unknown[];
  unlistable?: boolean;
  probe?: (params: Record<string, unknown>) => unknown;
  pickRom?: () => Promise<string | null>;
}) {
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    switch (name) {
      case "rom_library_list":
        if (options.unlistable) throw { code: "INTERNAL", message: "disk is full" };
        return { items: options.library ?? [], next_offset: null };
      case "rom_probe":
        if (options.probe) return options.probe(params);
        return {
          header: HEADER_A,
          layer: 2,
          profile_id: "clean-hb-a",
          profile_title: "Clean HB A",
          downgrade_reason: null,
          capabilities: [{ kind: "entity_read", available: true, reason: null }],
        };
      case "project_create_from_base":
        return {
          project: {
            id: params.id,
            title: params.title,
            base_blob_sha256: params.base_blob_sha256,
            head_rev: 0,
            created_at: 100,
          },
          header: HEADER_A,
          head_blob_sha256: SHA_A,
          capabilities: [],
        };
      case "project_import":
        return {
          project: {
            id: params.id,
            title: params.title,
            base_blob_sha256: SHA_A,
            head_rev: 0,
            created_at: 100,
          },
          header: HEADER_A,
          head_blob_sha256: SHA_A,
          capabilities: [],
        };
      default:
        throw { code: "UNKNOWN_COMMAND", message: name };
    }
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const onCreated = vi.fn();
  render(
    <NewProjectFlow
      client={client}
      pickRom={options.pickRom ?? (async () => "/games/clean.gba")}
      onCreated={onCreated}
    />,
  );
  return { invokeCommand, onCreated };
}

describe("NewProjectFlow", () => {
  it("creates a project from a game already added, after checking it", async () => {
    const { invokeCommand, onCreated } = setup({
      library: [
        {
          base_blob_sha256: SHA_A,
          project_count: 1,
          latest_created_at: 100,
          header: HEADER_A,
          layer: 2,
          profile_id: "clean-hb-a",
          profile_title: "Clean HB A",
          downgrade_reason: null,
        },
      ],
    });

    expect(
      await screen.findByRole("heading", { name: "Use a game you already added" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Use CLEAN_HB_A/i }));
    expect(screen.getByText("Checking the game…")).toBeTruthy();
    expect(await screen.findByText("Game recognised")).toBeTruthy();

    const titleInput = screen.getByRole("textbox", { name: /Project name/i }) as HTMLInputElement;
    expect(titleInput.value).toBe("CLEAN_HB_A — Hack 2");

    fireEvent.click(screen.getByRole("button", { name: "Create project" }));
    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    expect(invokeCommand).toHaveBeenCalledWith(
      "project_create_from_base",
      expect.objectContaining({
        base_blob_sha256: SHA_A,
        title: "CLEAN_HB_A — Hack 2",
      }),
    );
  });

  it("imports a new .gba file, shows Layer 1 downgrade reason, and fails closed on empty title", async () => {
    const { invokeCommand, onCreated } = setup({
      probe: () => ({
        header: HEADER_A,
        layer: 1,
        profile_id: null,
        profile_title: null,
        downgrade_reason: "no profile matched checksum",
        capabilities: [],
      }),
      pickRom: async () => "/games/unknown.gba",
    });

    fireEvent.click(await screen.findByRole("button", { name: /Choose \.gba file/i }));
    expect(await screen.findByText("Game not recognised")).toBeTruthy();
    expect(screen.getByText(/no profile matched checksum/i)).toBeTruthy();

    const titleInput = screen.getByRole("textbox", { name: /Project name/i });
    fireEvent.change(titleInput, { target: { value: "   " } });
    fireEvent.click(screen.getByRole("button", { name: "Create project" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(invokeCommand).not.toHaveBeenCalledWith("project_import", expect.anything());

    fireEvent.change(titleInput, { target: { value: "My Probe" } });
    fireEvent.click(screen.getByRole("button", { name: "Create project" }));
    await waitFor(() => expect(onCreated).toHaveBeenCalledTimes(1));
    expect(invokeCommand).toHaveBeenCalledWith(
      "project_import",
      expect.objectContaining({ rom_path: "/games/unknown.gba", title: "My Probe" }),
    );
  });

  it("fails closed on corrupt rom_probe errors without calling import or create", async () => {
    const { invokeCommand, onCreated } = setup({
      probe: () => {
        throw { code: "INVALID_PARAMS", message: "bad header checksum" };
      },
      pickRom: async () => "/games/corrupt.gba",
    });

    fireEvent.click(await screen.findByRole("button", { name: /Choose \.gba file/i }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("This game can't be opened");
    expect(alert.textContent).toContain("bad header checksum");
    expect(screen.queryByRole("button", { name: "Create project" })).toBeNull();
    expect(invokeCommand).not.toHaveBeenCalledWith("project_import", expect.anything());
    expect(invokeCommand).not.toHaveBeenCalledWith("project_create_from_base", expect.anything());
    expect(onCreated).not.toHaveBeenCalled();
  });

  it("says when imported ROMs can't be listed, and still takes a file", async () => {
    setup({ unlistable: true });
    expect((await screen.findByRole("alert")).textContent).toContain("disk is full");
    fireEvent.click(screen.getByRole("button", { name: /Choose .gba file/i }));
    expect(await screen.findByRole("button", { name: "Create project" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
