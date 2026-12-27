// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { APP_TITLE, App } from "./App";
import {
  type AgentAccess,
  PREVIEW_PROJECT_ID,
  type StudioClient,
  createPreviewStudioClient,
} from "./ipc/client";
import type { ProjectSnapshot, ProposalSummary } from "./ipc/types";
import { stubStageSize } from "./testing/fakeStage";
import { FAKE_PROJECT_ID, createFakeStudio } from "./testing/fakeStudio";

beforeEach(() => {
  window.innerWidth = 1440;
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const emulator = () => within(screen.getByRole("complementary", { name: "Emulator" }));
const play = async () => {
  await screen.findByRole("complementary", { name: "Emulator" });
  fireEvent.click(await emulator().findByRole("button", { name: "Play" }));
};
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

/** A desktop app whose library holds the preview project until it is deleted. */
function desktopApp({ unreadable = false } = {}) {
  const preview = createPreviewStudioClient();
  let deleted = false;
  const synced: Record<string, unknown>[] = [];
  const client: StudioClient = {
    ...preview,
    mode: "tauri",
    invokeCommand: async (name, params) => {
      const snapshot = (await preview.invokeCommand("project_get", {})) as ProjectSnapshot;
      const { project, header } = snapshot;
      const layer = { layer: 1, profile_id: null, profile_title: null, downgrade_reason: null };
      if (name === "project_list") {
        const item = { ...project, created_at: 1, header, ...layer };
        const other = { ...item, id: "other", title: "Other" };
        return { items: deleted ? [] : [item, other], next_offset: null };
      }
      if (name === "rom_library_list") return { items: [], next_offset: null };
      if (name === "workspace_state_sync") {
        synced.push(params);
        return { ok: true };
      }
      if (name === "project_get" && unreadable) throw { code: "INTERNAL", message: "unreadable" };
      if (name === "project_delete") {
        deleted = true;
        return { deleted_project_id: project.id, base_blob_sha256: project.base_blob_sha256 };
      }
      if (name.startsWith("project_") && deleted) throw { code: "NOT_FOUND", message: "gone" };
      if (name === "project_open" || name === "project_get") {
        return { ...snapshot, project: { ...project, id: params.project_id } };
      }
      return preview.invokeCommand(name, params);
    },
  };
  return { client, synced };
}

describe("App", () => {
  it("exports the Cartridge application title", () => {
    expect(APP_TITLE).toBe("Cartridge");
  });

  it("plays the open project, and Cmd+R loads a committed edit into the running game", async () => {
    const { client, commit, running } = playableApp();
    render(<App client={client} />);
    await play();
    await waitFor(() => expect(emulator().getByText("Playing · Original")).toBeTruthy());

    commit();
    await waitFor(() =>
      expect(emulator().getByText("A newer version is ready. Playing · Original")).toBeTruthy(),
    );
    expect(pressReload()).toBe(false);
    await waitFor(() => expect(emulator().getByText("Playing · v1")).toBeTruthy());
    expect(running()).toBe(1);
  });

  it("loads a new version into the running game from the conversation", async () => {
    const { client, commit, running } = playableApp();
    render(<App client={client} />);
    await play();
    await waitFor(() => expect(emulator().getByText("Playing · Original")).toBeTruthy());

    commit();
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    fireEvent.click(await chat.findByRole("button", { name: "Load this version" }));
    await waitFor(() => expect(emulator().getByText("Playing · v1")).toBeTruthy());
    expect(running()).toBe(1);
  });

  it("says why a version could not be loaded from the conversation", async () => {
    const { client, commit } = playableApp();
    const invoke = client.invokeCommand;
    const failing: StudioClient = {
      ...client,
      invokeCommand: async (name, params) => {
        if (name === "emu_reload_latest") throw { code: "EMULATOR_FAILED", message: "bad ROM" };
        return invoke(name, params);
      },
    };
    render(<App client={failing} />);
    await screen.findByRole("main", { name: "Agent chat" });
    commit();
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    const load = await chat.findByRole("button", { name: "Load this version" });
    fireEvent.click(load);
    expect(await screen.findByText("bad ROM")).toBeTruthy();
    await waitFor(() => expect(load.hasAttribute("disabled")).toBe(false));
  });

  it("counts the same suggestions in the side bar and inside the cartridge", async () => {
    const { client, commit } = playableApp();
    const suggestion = (id: string, overrides: Partial<ProposalSummary> = {}): ProposalSummary => ({
      id,
      project_id: PREVIEW_PROJECT_ID,
      request_id: `req-${id}`,
      expected_revision: 1,
      patch_json: JSON.stringify({ kind: "revert_to_revision", target_revision: 0 }),
      status: "pending",
      reject_reason: null,
      expires_at: 0,
      created_at: 1,
      ...overrides,
    });
    const tooLate = [
      suggestion("older", { expected_revision: 0 }),
      suggestion("expired", { expires_at: 1 }),
    ];
    let proposals = [suggestion("open"), ...tooLate];
    const invoke = client.invokeCommand;
    const suggesting: StudioClient = {
      ...client,
      invokeCommand: async (name, params) =>
        name === "proposal_list" ? proposals : invoke(name, params),
    };
    commit();
    const { container, unmount } = render(<App client={suggesting} />);
    const cartridge = await screen.findByRole("button", { name: /^Look inside/ });
    act(() => container.querySelector<HTMLElement>("#ws-rail-changes")?.focus());
    expect(await screen.findByText("1 waiting for you")).toBeTruthy();
    fireEvent.click(cartridge);
    expect(await screen.findByRole("button", { name: "Review 1 suggestion" })).toBeTruthy();
    unmount();

    proposals = tooLate;
    const next = render(<App client={suggesting} />);
    await screen.findByRole("button", { name: /^Look inside/ });
    expect(next.container.querySelector(".ws-rail-badge")).toBeNull();
  });

  it("keeps Cmd+K from opening the palette over another dialog", async () => {
    const { client } = playableApp();
    render(<App client={client} />);
    await screen.findByRole("complementary", { name: "Emulator" });
    fireEvent.click(await emulator().findByRole("button", { name: "Controls" }));
    const controls = await screen.findByRole("dialog", { name: "Controls" });
    await waitFor(() => expect(controls.contains(document.activeElement)).toBe(true));
    const palette = () => screen.queryByRole("dialog", { name: "Find a record" });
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
    await play();
    await waitFor(() => expect(emulator().getByText("Playing · Original")).toBeTruthy());
    fireEvent.click(emulator().getByRole("button", { name: "Save state" }));
    expect(await screen.findByText("Saved to slot 0")).toBeTruthy();
  });

  it("returns to the welcome screen when the open project is deleted", async () => {
    const { client, synced } = desktopApp();
    render(<App client={client} />);
    fireEvent.click(await screen.findByRole("button", { name: /^Open CARTRIDGE_HB/ }));
    await waitFor(() => expect(screen.queryByText("Open a game to start")).toBeNull());

    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    const library = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(await within(library).findByRole("button", { name: /^Delete CARTRIDGE_HB/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Delete project" }));

    expect(await screen.findByText("Open a game to start")).toBeTruthy();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByText(/No project open/i)).toBeTruthy();
    // MCP clients read the active project from here.
    expect(synced.at(-1)?.active_project_id).toBeNull();
  });

  it("reloads the welcome library after a change made in the library dialog", async () => {
    const { client } = desktopApp();
    render(<App client={client} />);
    await screen.findByRole("button", { name: /^Delete CARTRIDGE_HB/ });
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    const library = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(await within(library).findByRole("button", { name: /^Delete CARTRIDGE_HB/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Delete project" }));
    await within(library).findByText(/No projects yet/);
    fireEvent.click(within(library).getByRole("button", { name: "Close" }));

    expect(await screen.findByText(/No projects yet/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Open CARTRIDGE_HB/ })).toBeNull();
  });

  it("tells agents which entity is selected, and claims no takeover", async () => {
    const { client, synced } = desktopApp();
    render(<App client={client} />);
    fireEvent.click(await screen.findByRole("button", { name: /^Open CARTRIDGE_HB/ }));
    await waitFor(() => expect(screen.queryByText("Open a game to start")).toBeNull());
    expect(synced.at(-1)).toMatchObject({ selected_entity: null, human_takeover: false });

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const entities = await screen.findByRole("list", { name: "Matching records" });
    fireEvent.click((await within(entities).findAllByRole("button"))[0] as HTMLElement);
    await waitFor(() =>
      expect(synced.at(-1)?.selected_entity).toEqual({
        schema_id: expect.any(String),
        entity_id: expect.any(String),
      }),
    );

    // The first project's selection must never be reported as the next one's.
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Open Other" }));
    const inOther = () => synced.filter((s) => s.active_project_id === "other");
    await waitFor(() => expect(inOther()).not.toEqual([]));
    expect(inOther().map((s) => s.selected_entity)).toEqual(inOther().map(() => null));
  });

  it("starts another project with an empty message, also when one from the first fails late", async () => {
    let fail = () => {};
    const sendMessage = () =>
      new Promise((_, reject) => {
        fail = () => reject({ code: "NETWORK", message: "offline" });
      });
    const agent = { status: async () => null, sendMessage, newChat: async () => {} };
    const { client } = desktopApp();
    render(<App client={{ ...client, agent: agent as unknown as AgentAccess }} />);
    fireEvent.click(await screen.findByRole("button", { name: /^Open CARTRIDGE_HB/ }));
    const box = () => screen.getByLabelText<HTMLTextAreaElement>("Message");
    await waitFor(() => expect(box()).toBeTruthy());
    fireEvent.change(box(), { target: { value: "For the first game" } });
    fireEvent.keyDown(box(), { key: "Enter" });
    fireEvent.change(box(), { target: { value: "And one more thing" } });

    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Open Other" }));
    await waitFor(() => expect(box().value).toBe(""));
    await act(async () => fail());
    expect(box().value).toBe("");
  });

  it("clears a project that failed to load once it is deleted from the welcome screen", async () => {
    const { client } = desktopApp({ unreadable: true });
    render(<App client={client} />);
    fireEvent.click(await screen.findByRole("button", { name: /^Open CARTRIDGE_HB/ }));
    expect(await screen.findByText(/didn.t open/)).toBeTruthy();

    fireEvent.click(await screen.findByRole("button", { name: /^Delete CARTRIDGE_HB/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Delete project" }));
    await waitFor(() => expect(screen.queryByText(/didn.t open/)).toBeNull());
  });

  it("opens agent settings from the welcome screen, with no project", async () => {
    const saved = { configured: true, provider: "gemini", model: "gemini-x", has_key: true };
    const status = vi.fn(async () => ({ ...saved, base_url: null }));
    const configure = vi.fn(async () => ({ ...saved, base_url: null }));
    const { client } = desktopApp();
    render(<App client={{ ...client, agent: { status, configure } as unknown as AgentAccess }} />);

    fireEvent.click(await screen.findByRole("button", { name: "Agent settings" }));
    const setup = await screen.findByRole("dialog", { name: "Agent settings" });
    const model = await within(setup).findByRole("textbox", { name: "Model" });
    expect((model as HTMLInputElement).value).toBe("gemini-x");

    fireEvent.click(within(setup).getByRole("button", { name: "Connect" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(configure).toHaveBeenCalledTimes(1);
  });

  it("keeps agent settings open while it saves, so a failure is seen", async () => {
    const saved = { configured: true, provider: "gemini", model: "gemini-x", has_key: true };
    const status = async () => ({ ...saved, base_url: null });
    let fail = () => {};
    const configure = () =>
      new Promise((_, reject) => {
        fail = () => reject({ code: "INTERNAL", message: "keychain locked" });
      });
    const { client } = desktopApp();
    render(<App client={{ ...client, agent: { status, configure } as unknown as AgentAccess }} />);
    fireEvent.click(await screen.findByRole("button", { name: "Agent settings" }));
    const connect = await screen.findByRole("button", { name: "Connect" });
    fireEvent.click(connect);
    fireEvent.keyDown(connect, { key: "Escape" });
    fail();
    expect((await screen.findByRole("alert")).textContent).toContain("keychain locked");

    fireEvent.keyDown(connect, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("keeps Cmd+R from reloading the window with no project open", () => {
    const client = { ...createPreviewStudioClient(), mode: "tauri" as const };
    render(<App client={client} />);
    expect(pressReload()).toBe(false);
  });
});

describe("the browser preview's suggestion", () => {
  it("is approved in the chat, where its before and after stay", async () => {
    render(<App client={createPreviewStudioClient()} />);
    const card = within(
      await screen.findByRole("article", { name: "Suggestion for Tollgate Patrol" }),
    );
    expect(card.getByRole("button", { name: "Use Key" })).toBeTruthy();
    const approve = card.getByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);

    expect(await card.findByText("3 changes, saved")).toBeTruthy();
    expect(await screen.findByRole("heading", { name: /· v1$/ })).toBeTruthy();
    const side = (name: string) => card.getByRole("figure", { name }).textContent;
    await waitFor(() => expect(side("Before")).toContain("CAPTAIN MARA"));
    expect(side("After")).toContain("WARDEN MARA");
  });

  it("keeps the last After when a value is past its limit, as the app does", async () => {
    render(<App client={createPreviewStudioClient()} />);
    const card = within(
      await screen.findByRole("article", { name: "Suggestion for Tollgate Patrol" }),
    );
    fireEvent.change(card.getByRole("textbox", { name: "Level" }), { target: { value: "300" } });
    expect(await card.findByText("Must be 1 to 100")).toBeTruthy();
    const after = card.getByRole("figure", { name: "After" });
    await waitFor(() => expect(after.hasAttribute("data-out-of-date")).toBe(true));
    expect(after.textContent).toContain("Lv 20");
  });

  it("shows what was saved instead when it is approved with edits in Records", async () => {
    render(<App client={createPreviewStudioClient()} />);
    const chat = within(
      await screen.findByRole("article", { name: "Suggestion for Tollgate Patrol" }),
    );
    fireEvent.click(chat.getByRole("button", { name: "Open record" }));
    const card = within(await screen.findByRole("region", { name: "Waiting for you" }));
    fireEvent.change(await card.findByRole("textbox", { name: "Level" }), {
      target: { value: "33" },
    });
    const approve = card.getByRole("button", { name: "Approve with edits" });
    approve.focus();
    fireEvent.click(approve);

    expect(await screen.findByText(/approved with your edits$/)).toBeTruthy();
    const saved = within(
      await screen.findByRole("article", { name: "Suggestion for Tollgate Patrol" }),
    );
    expect(saved.getByText("3 changes, saved")).toBeTruthy();
    expect(saved.getByRole("figure", { name: "After" }).textContent).toContain("Lv 33");
    // The card in Records is gone, so focus goes to what is left there.
    const status = within(screen.getByRole("form")).getByText("No changes");
    await waitFor(() => expect(document.activeElement).toBe(status));
  });
});

describe("outside agent map state", () => {
  function mapDesktopApp({ blankMapName = false } = {}) {
    stubStageSize(400, 300);
    const capabilities = (["map_view", "entity_read", "entity_edit"] as const).map((kind) => ({
      kind,
      available: true,
      reason: null,
    }));
    const studio = createFakeStudio({ mode: "tauri", capabilities, configured: true });
    const synced: Record<string, unknown>[] = [];
    const invoke = studio.client.invokeCommand;
    studio.client.invokeCommand = async (name, params) => {
      if (name === "workspace_state_sync") {
        synced.push(params);
        return { ok: true };
      }
      if (name === "project_list") {
        const snap = (await invoke("project_get", {})) as ProjectSnapshot;
        const layer = { layer: 2, profile_id: null, profile_title: null, downgrade_reason: null };
        const base = { ...snap.project, created_at: 1, header: snap.header, ...layer };
        return { items: [base, { ...base, id: "other", title: "Other" }], next_offset: null };
      }
      if (name === "rom_library_list") return { items: [], next_offset: null };
      if ((name === "project_open" || name === "project_get") && params.project_id === "other") {
        const snap = (await invoke("project_get", {})) as ProjectSnapshot;
        return { ...snap, project: { ...snap.project, id: "other", title: "Other" } };
      }
      const res = await invoke(name, params);
      if (blankMapName && name === "map_look" && res && typeof res === "object" && "look" in res) {
        const look = (res as { look: Record<string, unknown> }).look;
        return { ...res, look: { ...look, name: "   " } };
      }
      return res;
    };
    return { client: studio.client, synced };
  }

  const mapCanvas = () => document.querySelector(".crt-map-canvas") as HTMLCanvasElement;
  const squarePos = (x: number, y: number) => {
    const style = (document.querySelector(".crt-map-marks") as HTMLElement).style.transform;
    const [ox = 0, oy = 0, zoom = 1] = style.match(/-?[\d.]+/g)?.map(Number) ?? [];
    const box = zoom * 16;
    return { clientX: ox + (x + 0.5) * box, clientY: oy + (y + 0.5) * box };
  };

  it("sends the map to outside agents when a point changes", async () => {
    const { client, synced } = mapDesktopApp();
    render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
    await screen.findByRole("main", { name: "Agent chat" });

    const tools = within(screen.getByRole("navigation", { name: "Tools" }));
    fireEvent.click(tools.getByRole("button", { name: "Map" }));
    await waitFor(() =>
      expect(document.querySelector('.crt-map-mark[aria-label^="MOSS WARDEN"]')).toBeTruthy(),
    );

    // Picking a person reports map.picked without setting selected_entity.
    fireEvent.click(
      document.querySelector('.crt-map-mark[aria-label^="MOSS WARDEN"]') as HTMLElement,
    );
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "Lower Stair",
        picked: { schema_id: "people", entity_id: "lower:1" },
        points: [],
      }),
    );
    expect(synced.at(-1)?.selected_entity).toBeNull();

    // Placing a point sends map.points to outside agents.
    const bar = within(document.querySelector(".crt-map-viewer > .crt-map-toolbar") as HTMLElement);
    fireEvent.click(bar.getByRole("button", { name: "Point" }));
    const at = squarePos(4, 4);
    fireEvent.pointerDown(mapCanvas(), { ...at, pointerId: 1, button: 0, buttons: 1 });
    fireEvent.pointerUp(mapCanvas(), { ...at, pointerId: 1, button: 0, buttons: 0 });
    fireEvent.click(mapCanvas(), { ...at, detail: 1 });

    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "Lower Stair",
        picked: { schema_id: "people", entity_id: "lower:1" },
        points: [{ n: 1, map_id: "lower", x: 4, y: 4 }],
      }),
    );

    // Removing the point updates outside agents back to empty points.
    const pointsBar = within(document.querySelector(".crt-map-points") as HTMLElement);
    fireEvent.click(pointsBar.getByRole("button", { name: /^Remove ①/ }));
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "Lower Stair",
        picked: { schema_id: "people", entity_id: "lower:1" },
        points: [],
      }),
    );
  });

  it("sends nothing during a drag", async () => {
    const { client, synced } = mapDesktopApp();
    render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
    await screen.findByRole("main", { name: "Agent chat" });

    const tools = within(screen.getByRole("navigation", { name: "Tools" }));
    fireEvent.click(tools.getByRole("button", { name: "Map" }));
    await waitFor(() =>
      expect(document.querySelector('.crt-map-mark[aria-label^="MOSS WARDEN"]')).toBeTruthy(),
    );

    // Wait for initial map sync to settle before starting a drag on an unpicked person.
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "Lower Stair",
        picked: null,
        points: [],
      }),
    );
    const beforeDrag = synced.length;

    // Dragging an unpicked person picks at drag start, so nothing may sync while active.
    const from = squarePos(2, 4);
    const mid = squarePos(3, 4);
    const to = squarePos(4, 4);
    fireEvent.pointerDown(mapCanvas(), { ...from, pointerId: 1, button: 0, buttons: 1 });
    fireEvent.pointerMove(mapCanvas(), { ...mid, pointerId: 1, button: 0, buttons: 1 });
    fireEvent.pointerMove(mapCanvas(), { ...to, pointerId: 1, button: 0, buttons: 1 });
    await act(async () => {});
    expect(synced.length).toBe(beforeDrag);

    // Dropping ends the drag and now reports the picked person.
    fireEvent.pointerUp(mapCanvas(), { ...to, pointerId: 1, button: 0, buttons: 0 });
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "Lower Stair",
        picked: { schema_id: "people", entity_id: "lower:1" },
        points: [],
      }),
    );

    // Camera zoom and pan never send workspace updates.
    const beforeCamera = synced.length;
    const bar = within(document.querySelector(".crt-map-viewer > .crt-map-toolbar") as HTMLElement);
    fireEvent.click(bar.getByRole("button", { name: "Zoom in" }));
    fireEvent.wheel(mapCanvas(), { deltaX: 24, deltaY: 16 });
    await act(async () => {});
    expect(synced.length).toBe(beforeCamera);
  });

  it("sends person points, area points after drag, trimmed names, and clears on project switch", async () => {
    const { client, synced } = mapDesktopApp({ blankMapName: true });
    render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
    await screen.findByRole("main", { name: "Agent chat" });

    const tools = within(screen.getByRole("navigation", { name: "Tools" }));
    fireEvent.click(tools.getByRole("button", { name: "Map" }));
    await waitFor(() =>
      expect(document.querySelector('.crt-map-mark[aria-label^="MOSS WARDEN"]')).toBeTruthy(),
    );

    // A blank map name falls back to the map id so workspace_state_sync never fails validation.
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "lower",
        picked: null,
        points: [],
      }),
    );

    // Pointing at a person sends entity, and dragging an area stays silent until drop.
    const bar = within(document.querySelector(".crt-map-viewer > .crt-map-toolbar") as HTMLElement);
    fireEvent.click(bar.getByRole("button", { name: "Point" }));
    const personAt = squarePos(2, 4);
    fireEvent.pointerDown(mapCanvas(), { ...personAt, pointerId: 1, button: 0, buttons: 1 });
    fireEvent.pointerUp(mapCanvas(), { ...personAt, pointerId: 1, button: 0, buttons: 0 });
    fireEvent.click(mapCanvas(), { ...personAt, detail: 1 });
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "lower",
        picked: null,
        points: [
          {
            n: 1,
            map_id: "lower",
            x: 2,
            y: 4,
            entity: { schema_id: "people", entity_id: "lower:1" },
          },
        ],
      }),
    );

    const beforeArea = synced.length;
    const areaStart = squarePos(4, 3);
    const areaEnd = squarePos(6, 5);
    fireEvent.pointerDown(mapCanvas(), { ...areaStart, pointerId: 2, button: 0, buttons: 1 });
    fireEvent.pointerMove(mapCanvas(), { ...areaEnd, pointerId: 2, button: 0, buttons: 1 });
    await act(async () => {});
    expect(synced.length).toBe(beforeArea);

    fireEvent.pointerUp(mapCanvas(), { ...areaEnd, pointerId: 2, button: 0, buttons: 0 });
    await waitFor(() =>
      expect(synced.at(-1)?.map).toEqual({
        map_id: "lower",
        name: "lower",
        picked: null,
        points: [
          {
            n: 1,
            map_id: "lower",
            x: 2,
            y: 4,
            entity: { schema_id: "people", entity_id: "lower:1" },
          },
          { n: 2, map_id: "lower", x: 4, y: 3, to: [6, 5] },
        ],
      }),
    );

    // Switching projects clears the previous project's map state.
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Open Other" }));
    await waitFor(() =>
      expect(synced.filter((s) => s.active_project_id === "other").at(-1)?.map).toBeNull(),
    );
  });
});
