// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ProjectLibrary } from "./ProjectLibrary";

afterEach(cleanup);

const PROJECT = {
  id: "p-1",
  title: "Hard Mode",
  base_blob_sha256: "aa".repeat(32),
  head_rev: 3,
  created_at: 1_700_000_100,
  header: null,
  layer: 1,
  profile_id: null,
  profile_title: null,
  downgrade_reason: null,
};

/** A project whose latest version doesn't open. `opens` is the newest one that does. */
function setup(opens: number | null) {
  let locked = true;
  const invokeCommand = vi.fn(async (name: string, _params: Record<string, unknown>) => {
    switch (name) {
      case "project_list":
        return { items: [PROJECT], next_offset: null };
      case "rom_library_list":
        return { items: [], next_offset: null };
      case "project_open":
        if (locked) throw { code: "INVALID_PARAMS", message: "invalid input: bad check value" };
        return {
          project: { ...PROJECT, head_rev: 4 },
          header: {
            platform_id: "gba",
            title: "CLEAN_HB_A",
            game_code: "CHA0",
            maker_code: "00",
            version: 0,
            header_checksum_valid: true,
            rom_size: 16384,
            sha256: "bb".repeat(32),
          },
          head_blob_sha256: "bb".repeat(32),
          capabilities: [],
        };
      case "project_newest_openable":
        return { head_rev: 3, rev: opens };
      case "changes_revert_propose":
        return { id: "back" };
      case "changes_commit":
        locked = false;
        return { rev: 4 };
      default:
        throw { code: "UNKNOWN_COMMAND", message: name };
    }
  });
  const onOpened = vi.fn();
  const client = {
    mode: "tauri" as const,
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  render(<ProjectLibrary client={client} onOpened={onOpened} />);
  return { invokeCommand, onOpened };
}

const open = async () =>
  fireEvent.click(await screen.findByRole("button", { name: "Open Hard Mode" }));

describe("a project whose latest version doesn't open", () => {
  it.each([
    [1, "Go back to v1", "v1 still opens"],
    [0, "Go back to the original game", "The original game still opens"],
  ])("offers version %i and opens once the person goes back", async (rev, button, words) => {
    const { invokeCommand, onOpened } = setup(rev);
    await open();

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Hard Mode can't be opened at v3");
    expect(alert.textContent).toContain(words);
    expect(alert.textContent).toContain("bad check value");
    expect(invokeCommand).not.toHaveBeenCalledWith("changes_commit", expect.anything());

    fireEvent.click(screen.getByRole("button", { name: button }));
    await waitFor(() => expect(onOpened).toHaveBeenCalledWith("p-1"));
    expect(invokeCommand).toHaveBeenCalledWith(
      "changes_revert_propose",
      expect.objectContaining({ project_id: "p-1", target_revision: rev, expected_revision: 3 }),
    );
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([null, 3])("only says why when there is nothing to go back to (%s)", async (rev) => {
    const { onOpened } = setup(rev);
    await open();

    expect((await screen.findByRole("alert")).textContent).toContain("bad check value");
    expect(screen.queryByRole("button", { name: /Go back/ })).toBeNull();
    expect(onOpened).not.toHaveBeenCalled();
  });
});
