// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { createPreviewStudioClient } from "../ipc/client";
import { ProjectOpenPanel } from "./ProjectOpenPanel";

afterEach(cleanup);

const EMERALD = {
  id: "p-1",
  title: "First Hack",
  base_blob_sha256: "ab".repeat(32),
  head_rev: 3,
  created_at: 1_700_000_000,
};

type Handler = (params: Record<string, unknown>) => unknown;

async function snapshotFor(id: unknown) {
  const base = (await createPreviewStudioClient().invokeCommand("project_get", {})) as {
    project: object;
  };
  return { ...base, project: { ...base.project, id } };
}

function setup(handlers: Record<string, Handler>, pickRom: () => Promise<string | null>) {
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    const handler = handlers[name];
    if (!handler) throw { code: "UNKNOWN_COMMAND", message: name };
    return handler(params);
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const onOpened = vi.fn();
  render(<ProjectOpenPanel client={client} pickRom={pickRom} onOpened={onOpened} />);
  const calls = (name: string) => invokeCommand.mock.calls.filter(([n]) => n === name);
  return { onOpened, calls };
}

const openRom = () => screen.getByRole("button", { name: "Open a game" });

describe("ProjectOpenPanel", () => {
  it("imports the picked ROM and hands over the project the runtime created", async () => {
    const { onOpened, calls } = setup(
      { project_list: () => [], project_import: (p) => snapshotFor(p.id) },
      async () => "/games/My Hack v2.gba",
    );
    fireEvent.click(openRom());

    await waitFor(() => expect(onOpened).toHaveBeenCalledTimes(1));
    const params = calls("project_import")[0]?.[1];
    expect(params).toEqual({
      id: expect.stringMatching(/\S/),
      rom_path: "/games/My Hack v2.gba",
      title: "My Hack v2",
    });
    expect(onOpened).toHaveBeenCalledWith(params?.id);
  });

  it("changes nothing and shows no error when the file dialog is cancelled", async () => {
    const pickRom = vi.fn(async () => null);
    const { onOpened, calls } = setup({ project_list: () => [] }, pickRom);
    fireEvent.click(openRom());

    await waitFor(() => expect(pickRom).toHaveBeenCalled());
    await waitFor(() => expect(openRom().getAttribute("aria-disabled")).not.toBe("true"));
    expect(calls("project_import")).toHaveLength(0);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(onOpened).not.toHaveBeenCalled();
  });

  it("explains an invalid ROM by file name and reason", async () => {
    const { onOpened } = setup(
      {
        project_list: () => [],
        project_import: () => {
          throw { code: "INVALID_PARAMS", message: "header checksum mismatch" };
        },
      },
      async () => "C:\\games\\notes.gba",
    );
    fireEvent.click(openRom());

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("notes.gba");
    expect(alert.textContent).toContain("header checksum mismatch");
    expect(onOpened).not.toHaveBeenCalled();
  });

  it("names the existing project on a duplicate import and lets it be reopened", async () => {
    let listed: unknown[] = [];
    const { onOpened, calls } = setup(
      {
        project_list: () => listed,
        project_import: () => {
          listed = [EMERALD];
          throw {
            code: "ROM_ALREADY_IMPORTED",
            message: "This game is already in the project 'First Hack'",
          };
        },
        project_open: (p) => snapshotFor(p.project_id),
      },
      async () => "/games/hack.gba",
    );
    fireEvent.click(openRom());

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("You already have this game");
    expect(alert.textContent).toContain(
      "This game is already in the project 'First Hack'. Open it from the list.",
    );
    fireEvent.click(await screen.findByRole("button", { name: "Open First Hack" }));
    await waitFor(() => expect(onOpened).toHaveBeenCalledWith("p-1"));
    expect(calls("project_open")[0]?.[1]).toEqual({ project_id: "p-1" });
  });

  it("keeps the panel usable when reopening a project fails", async () => {
    const { onOpened } = setup(
      {
        project_list: () => [EMERALD],
        project_open: () => {
          throw { code: "INTERNAL", message: "blob aa!=bb" };
        },
      },
      async () => null,
    );
    const row = await screen.findByRole("button", { name: "Open First Hack" });
    fireEvent.click(row);

    expect((await screen.findByRole("alert")).textContent).toContain("blob aa!=bb");
    expect(onOpened).not.toHaveBeenCalled();
    expect(row.getAttribute("aria-disabled")).not.toBe("true");
  });

  it("reports a file dialog or project list that fails instead of looking empty", async () => {
    setup(
      {
        project_list: () => {
          throw { code: "INTERNAL", message: "db: locked" };
        },
      },
      async () => {
        throw new Error("dialog.open not allowed");
      },
    );
    expect((await screen.findByRole("alert")).textContent).toContain("db: locked");
    fireEvent.click(openRom());
    expect(await screen.findByText(/dialog\.open not allowed/)).toBeTruthy();
  });

  it("reads the project list again on request after it failed, keeping focus", async () => {
    let failed = false;
    setup(
      {
        project_list: () => {
          if (failed) return [EMERALD];
          failed = true;
          throw { code: "INTERNAL", message: "db: locked" };
        },
      },
      async () => null,
    );
    const retry = await screen.findByRole("button", { name: "Try again" });
    retry.focus();
    fireEvent.click(retry);
    expect(await screen.findByRole("button", { name: "Open First Hack" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(openRom());
  });

  it("lists the new project when the panel stays on screen after an import", async () => {
    let listed: unknown[] = [];
    setup(
      {
        project_list: () => listed,
        project_import: (p) => {
          listed = [EMERALD];
          return snapshotFor(p.id);
        },
      },
      async () => "/games/hack.gba",
    );
    fireEvent.click(openRom());
    expect(await screen.findByRole("button", { name: "Open First Hack" })).toBeTruthy();
  });

  it("starts one import even when Open is pressed twice", async () => {
    let finish: (path: string | null) => void = () => {};
    const pickRom = vi.fn(
      () =>
        new Promise<string | null>((resolve) => {
          finish = resolve;
        }),
    );
    const { calls, onOpened } = setup(
      { project_list: () => [], project_import: (p) => snapshotFor(p.id) },
      pickRom,
    );
    // One batch, so the second press lands before React disables the button.
    act(() => {
      openRom().click();
      openRom().click();
    });
    finish("/games/hack.gba");

    await waitFor(() => expect(onOpened).toHaveBeenCalledTimes(1));
    expect(pickRom).toHaveBeenCalledTimes(1);
    expect(calls("project_import")).toHaveLength(1);
  });
});
