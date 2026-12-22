// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { APP_TITLE, App } from "./App";
import { PREVIEW_PROJECT_ID, type StudioClient, createPreviewStudioClient } from "./ipc/client";
import type { ProjectSnapshot } from "./ipc/types";

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const emulator = () => within(screen.getByRole("complementary", { name: "Emulator" }));
const pressReload = () => fireEvent.keyDown(window, { key: "r", code: "KeyR", metaKey: true });

/** A playable project whose head moves when `commit` is called, as a save in the inspector does. */
function playableApp() {
  const preview = createPreviewStudioClient();
  let head = 0;
  let loaded: number | null = null;
  let paused = false;
  const sha = (rev: number) => `sha-${rev}`;
  const status = () => ({
    project_id: loaded === null ? null : PREVIEW_PROJECT_ID,
    loaded_rev: loaded,
    loaded_artifact_sha256: loaded === null ? null : sha(loaded),
    core_version: loaded === null ? null : "mgba",
    frame: 0,
    paused,
    speed: 1,
    keys: 0,
  });
  const client: StudioClient = {
    ...preview,
    invokeCommand: async (name, params) => {
      if (name === "emu_capture_frame") {
        if (loaded === null) throw { code: "EMULATOR_NOT_LOADED", message: "no game" };
        return { status: status(), frame_sha256: "f" };
      }
      if (name === "emu_reload_latest") loaded = head;
      if (name === "emu_pause") paused = params.paused === true;
      if (name.startsWith("emu_")) return status();
      const raw = await preview.invokeCommand(name, params);
      if (name !== "project_get") return raw;
      const snapshot = raw as ProjectSnapshot;
      return {
        ...snapshot,
        project: { ...snapshot.project, head_rev: head },
        head_blob_sha256: sha(head),
        capabilities: [{ kind: "playtest", available: true, reason: null }],
      };
    },
  };
  const commit = () => {
    head += 1;
    client.emitPreviewEvent?.({
      seq: head,
      project_id: PREVIEW_PROJECT_ID,
      kind: "revision.committed",
      payload: { rev: head },
      timestamp_ms: 1,
    });
  };
  return { client, commit, running: () => loaded };
}

describe("App", () => {
  it("exports the Cartridge application title", () => {
    expect(APP_TITLE).toBe("Cartridge");
  });

  it("plays the open project, and Cmd+R loads a committed edit into the running game", async () => {
    const { client, commit, running } = playableApp();
    render(<App client={client} />);
    fireEvent.click(await emulator().findByRole("button", { name: "Play" }));
    await waitFor(() => expect(emulator().getByText("Playing · Original")).toBeTruthy());

    commit();
    await waitFor(() =>
      expect(emulator().getByText("New changes ready. Playing · Original")).toBeTruthy(),
    );
    expect(pressReload()).toBe(false);
    await waitFor(() => expect(emulator().getByText("Playing · v1")).toBeTruthy());
    expect(running()).toBe(1);
  });

  it("keeps Cmd+K from opening the palette over another dialog", async () => {
    const { client } = playableApp();
    render(<App client={client} />);
    fireEvent.click(await emulator().findByRole("button", { name: "Controls" }));
    const controls = await screen.findByRole("dialog", { name: "Controls" });
    await waitFor(() => expect(controls.contains(document.activeElement)).toBe(true));
    const palette = () => screen.queryByRole("dialog", { name: "Command palette" });
    fireEvent.keyDown(controls, { key: "k", metaKey: true });
    expect(palette()).toBeNull();

    fireEvent.click(within(controls).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(controls.isConnected).toBe(false));
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(palette()).toBeTruthy();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(palette()).toBeNull();
  });

  it("shows emulator notices as toasts", async () => {
    const { client } = playableApp();
    render(<App client={client} />);
    fireEvent.click(await emulator().findByRole("button", { name: "Play" }));
    await waitFor(() => expect(emulator().getByText("Playing · Original")).toBeTruthy());
    fireEvent.click(emulator().getByRole("button", { name: "Save state" }));
    expect(await screen.findByText("Saved to slot 0")).toBeTruthy();
  });

  it("keeps Cmd+R from reloading the window with no project open", () => {
    const client = { ...createPreviewStudioClient(), mode: "tauri" as const };
    render(<App client={client} />);
    expect(emulator().getByText("Open a project to play it here.")).toBeTruthy();
    expect(pressReload()).toBe(false);
  });
});
