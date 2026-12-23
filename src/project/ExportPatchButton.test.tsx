// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { type StudioClient, createPreviewStudioClient } from "../ipc/client";
import type { PickPatchDestination } from "./exportPatch";

afterEach(cleanup);

const BASE = "ab".repeat(32);

/** The desktop app with one open project at r3, driven through its real toolbar. */
async function openApp(
  pickPatchDestination: PickPatchDestination,
  exportPatch: (params: Record<string, unknown>) => unknown = () => null,
  title = "My Hack",
) {
  const preview = createPreviewStudioClient();
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    if (name === "patch_export") return exportPatch(params);
    const raw = await preview.invokeCommand(name, params);
    if (name !== "project_get") return raw;
    const snapshot = raw as { project: object };
    return {
      ...snapshot,
      project: { ...snapshot.project, id: "p-1", title, head_rev: 3, base_blob_sha256: BASE },
      capabilities: [{ kind: "patch_export", available: true, reason: null }],
    };
  });
  const client: StudioClient = { ...preview, mode: "tauri", invokeCommand };
  render(
    <App client={client} initialProjectId="p-1" pickPatchDestination={pickPatchDestination} />,
  );
  await screen.findByText(`${title} · v3`);
  return () => invokeCommand.mock.calls.filter(([n]) => n === "patch_export").map(([, p]) => p);
}

const openProjectMenu = async () => {
  fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
  return screen.findByRole("menuitem", { name: /Export(ing)? patch…/ });
};
const isDisabled = (el: HTMLElement) => el.getAttribute("aria-disabled") === "true";
const notifications = () => screen.getByRole("region", { name: "Notifications" });

const exported = (params: Record<string, unknown>) => ({
  project_id: params.project_id,
  target_rev: params.target_rev,
  target_sha256: "cd".repeat(32),
  path: params.dest_handle,
  size: 120,
});

describe("ExportPatchButton", () => {
  it("exports the committed revision to the picked file and says where it went", async () => {
    let finish: () => void = () => {};
    const pick = vi.fn(async () => "/out/v1.bps");
    const calls = await openApp(pick, async (params) => {
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return exported(params);
    });
    const item = await openProjectMenu();
    fireEvent.click(item);

    expect(await within(notifications()).findByText(/Exporting v3/)).toBeTruthy();
    const busyItem = await openProjectMenu();
    expect(busyItem.getAttribute("aria-busy")).toBe("true");
    fireEvent.keyDown(busyItem, { key: "Escape" });
    expect(pick).toHaveBeenCalledWith("My Hack v3.bps");
    expect(calls()).toEqual([
      {
        project_id: "p-1",
        base_sha256: BASE,
        target_rev: 3,
        dest_handle: "/out/v1.bps",
        // The system dialog already asked about an existing file with this exact name.
        replace_existing: true,
      },
    ]);

    await act(async () => finish());
    expect(await within(notifications()).findByText("Patch exported")).toBeTruthy();
    expect(notifications().textContent).toContain("v3 is saved as v1.bps");
    expect(notifications().textContent).not.toContain("Exporting");
    expect(isDisabled(await openProjectMenu())).toBe(false);
  });

  it("never replaces a file the dialog did not ask about", async () => {
    const calls = await openApp(
      async () => "/out/v1",
      () => {
        throw {
          code: "INVALID_PARAMS",
          message: "invalid input: a different patch uses this name",
        };
      },
    );
    fireEvent.click(await openProjectMenu());

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("v1.bps wasn't exported");
    expect(alert.textContent).toContain("a different patch uses this name");
    expect(alert.textContent).not.toContain("invalid input");
    expect(calls()[0]).toMatchObject({ dest_handle: "/out/v1.bps", replace_existing: false });
    expect(isDisabled(await openProjectMenu())).toBe(false);
  });

  it("does nothing when the save dialog is cancelled", async () => {
    const pick = vi.fn(async () => null);
    const calls = await openApp(pick);
    fireEvent.click(await openProjectMenu());

    await waitFor(() => expect(pick).toHaveBeenCalled());
    expect(isDisabled(await openProjectMenu())).toBe(false);
    expect(calls()).toEqual([]);
    expect(notifications().textContent).toBe("");
  });

  it("reports a save dialog that fails to open", async () => {
    await openApp(async () => {
      throw new Error("dialog.save not allowed");
    });
    fireEvent.click(await openProjectMenu());
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The save dialog didn't open");
    expect(alert.textContent).toContain("dialog.save not allowed");
  });

  it("clears an old failure when the next export starts, then still reports its result", async () => {
    let answer: (path: string | null) => void = () => {};
    let refuse = true;
    const pick = () =>
      new Promise<string | null>((resolve) => {
        answer = resolve;
      });
    await openApp(pick, (params) => {
      if (refuse) throw { code: "INTERNAL", message: "io: Permission denied" };
      return exported(params);
    });
    fireEvent.click(await openProjectMenu());
    await act(async () => answer("/locked/v1.bps"));
    expect((await screen.findByRole("alert")).textContent).toContain("Permission denied");

    refuse = false;
    fireEvent.click(await openProjectMenu());
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    await act(async () => answer("/out/v1.bps"));
    expect(await within(notifications()).findByText("Patch exported")).toBeTruthy();
  });

  it("opens one save dialog even when pressed twice", async () => {
    const pick = vi.fn(() => new Promise<string | null>(() => {}));
    await openApp(pick);
    const item = await openProjectMenu();
    // One batch, so the second press lands before React disables the item.
    act(() => {
      item.click();
      item.click();
    });
    expect(pick).toHaveBeenCalledTimes(1);
  });

  it("suggests a file name every system accepts", async () => {
    const pick = vi.fn(async () => null);
    await openApp(pick, undefined, "..A/B: C?");
    fireEvent.click(await openProjectMenu());
    await waitFor(() => expect(pick).toHaveBeenCalledWith("A-B- C- v3.bps"));
  });

  it("stays reachable and explains why it can't export", async () => {
    const preview = createPreviewStudioClient();
    const { unmount } = render(
      <App client={{ ...preview, mode: "tauri", invokeCommand: async () => [] }} />,
    );
    const idleItem = await openProjectMenu();
    expect(isDisabled(idleItem)).toBe(true);
    expect(screen.getByRole("menuitem", { description: "Available once a game is loaded" })).toBe(
      idleItem,
    );
    unmount();

    render(<App client={preview} />);
    await screen.findByRole("heading", { name: /CARTRIDGE_HB \(Preview\) ·/ });
    const previewItem = await openProjectMenu();
    expect(await screen.findByRole("menuitem", { description: "preview mode is read-only" })).toBe(
      previewItem,
    );
    expect(isDisabled(previewItem)).toBe(true);
  });
});
