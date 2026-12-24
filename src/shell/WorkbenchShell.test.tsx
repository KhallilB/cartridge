// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { PREVIEW_PROJECT_ID, type StudioClient, createPreviewStudioClient } from "../ipc/client";
import { createStudioStore } from "../state/studioStore";
import { ActivityStrip } from "./ActivityStrip";
import { CommandPalette } from "./CommandPalette";
import { WorkbenchShell, type WorkbenchShellProps } from "./WorkbenchShell";
import { useWorkspaceLayout } from "./useWorkspaceLayout";

const shellClient = createPreviewStudioClient();
function Shell(props: Omit<WorkbenchShellProps, "layout" | "client">) {
  return <WorkbenchShell {...props} client={shellClient} layout={useWorkspaceLayout()} />;
}

beforeEach(() => {
  window.innerWidth = 1440;
});
afterEach(() => {
  cleanup();
});

describe("WorkbenchShell, CommandPalette, and ActivityStrip", () => {
  it("puts the chat in the centre, with the drawer shut and the emulator beside it", async () => {
    const store = createStudioStore(createPreviewStudioClient());
    await store.connect(PREVIEW_PROJECT_ID);
    render(
      <Shell
        state={store.getSnapshot()}
        onOpenPalette={vi.fn()}
        onReconnect={vi.fn()}
        centre={<main>Chat slot</main>}
        drawer={<p>Drawer slot</p>}
        emulator={<p>Emulator slot</p>}
      />,
    );
    expect(screen.getByRole("navigation", { name: "Tools" })).toBeTruthy();
    expect(screen.getByRole("main").textContent).toBe("Chat slot");
    const emulator = screen.getByRole("complementary", { name: "Emulator" });
    expect(emulator.textContent).toBe("Emulator slot");
    expect(screen.queryByRole("complementary", { name: "Records panel" })).toBeNull();
    expect(screen.getByText("Game recognised")).toBeTruthy();
  });

  it("opens Cmd+K palette, searches records via entity_search, selects with keyboard, and restores focus on Escape", async () => {
    const client = createPreviewStudioClient();
    const invokeSpy = vi.spyOn(client, "invokeCommand");
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);

    const onSelect = vi.fn();
    const onClose = vi.fn();

    const { rerender } = render(
      <div>
        <button type="button" data-testid="trigger-btn">
          Jump
        </button>
        <CommandPalette
          open={false}
          client={client}
          state={store.getSnapshot()}
          onSelect={onSelect}
          onClose={onClose}
        />
      </div>,
    );

    const trigger = screen.getByTestId("trigger-btn");
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    rerender(
      <div>
        <button type="button" data-testid="trigger-btn">
          Jump
        </button>
        <CommandPalette
          open={true}
          client={client}
          state={store.getSnapshot()}
          onSelect={onSelect}
          onClose={onClose}
        />
      </div>,
    );

    const dialog = screen.getByRole("dialog", { name: "Find a record" });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    const input = screen.getByRole("combobox", { name: "Search records" });
    expect(document.activeElement).toBe(input);

    fireEvent.change(input, { target: { value: "Title" } });

    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith(
        "entity_search",
        expect.objectContaining({
          project_id: PREVIEW_PROJECT_ID,
          schema_id: "rom_sections",
          query: "Title",
        }),
      );
      expect(screen.getByText("ROM Title Block")).toBeTruthy();
    });

    fireEvent.keyDown(input, { key: "Enter" });
    expect(onSelect).toHaveBeenCalledWith({
      schemaId: "rom_sections",
      entityId: "hdr-title",
      label: "ROM Title Block",
    });

    // Escape closes and restores focus to trigger button.
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();

    rerender(
      <div>
        <button type="button" data-testid="trigger-btn">
          Jump
        </button>
        <CommandPalette
          open={false}
          client={client}
          state={store.getSnapshot()}
          onSelect={onSelect}
          onClose={onClose}
        />
      </div>,
    );
    expect(document.activeElement).toBe(trigger);
  });

  it("renders live StudioEvent updates in ActivityStrip with monotonic sequence numbers", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);

    const { rerender } = render(<ActivityStrip client={client} state={store.getSnapshot()} />);
    expect(screen.getByText("Nothing has happened yet.")).toBeTruthy();

    act(() => {
      client.emitPreviewEvent?.({
        seq: 1,
        project_id: PREVIEW_PROJECT_ID,
        kind: "project.opened",
        payload: { title: "CARTRIDGE_HB" },
        timestamp_ms: 1_700_000_000_000,
      });
      client.emitPreviewEvent?.({
        seq: 2,
        project_id: PREVIEW_PROJECT_ID,
        kind: "agent.focus",
        payload: {
          entity_type: "rom_sections",
          entity_id: "hdr-title",
          summary: "Inspecting header title",
        },
        timestamp_ms: 1_700_000_000_500,
      });
    });

    rerender(<ActivityStrip client={client} state={store.getSnapshot()} />);
    expect(screen.getByText("#0001")).toBeTruthy();
    expect(screen.getByText("#0002")).toBeTruthy();
    expect(screen.getByText("Inspecting header title")).toBeTruthy();
  });

  it("names a suggestion by what the agent says it changes", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);
    const patches = [{ offset: 16, bytes: [5] }];
    const parts = [{ name: "Lives", number: true, can_be_negative: false }];
    const words = { what_changes: "You start with 5 lives.", parts };
    for (const [seq, said] of [
      [1, words],
      [2, {}],
    ] as const)
      client.emitPreviewEvent?.({
        seq,
        project_id: PREVIEW_PROJECT_ID,
        kind: "proposal.created",
        payload: {
          id: `prop-${seq}`,
          project_id: PREVIEW_PROJECT_ID,
          request_id: `agent-${seq}`,
          expected_revision: 0,
          status: "pending",
          reject_reason: null,
          expires_at: 0,
          created_at: 0,
          patch_json: JSON.stringify({ kind: "byte_patches", patches, ...said }),
        },
        timestamp_ms: 1,
      });
    render(<ActivityStrip client={client} state={store.getSnapshot()} />);
    const rows = screen.getAllByRole("listitem").map((row) => row.textContent);
    expect(rows).toEqual([
      "#0002SuggestionThis suggestion doesn't say what it changes.",
      "#0001SuggestionYou start with 5 lives.",
    ]);
    expect(screen.getByText("You start with 5 lives.").tagName).toBe("BDI");
  });

  it("names the pane an agent opened as the panel does", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);
    for (const [seq, pane] of [
      [1, "bytes"],
      [2, "records"],
    ] as const)
      client.emitPreviewEvent?.({
        seq,
        project_id: PREVIEW_PROJECT_ID,
        kind: "ui.navigate",
        payload: { pane, entity_type: null, entity_id: null },
        timestamp_ms: 1,
      });
    render(<ActivityStrip client={client} state={store.getSnapshot()} />);
    const rows = screen.getAllByRole("listitem").map((row) => row.textContent);
    expect(rows).toEqual(["#0002Agent openedRecords", "#0001Agent openedBytes"]);
  });

  it("keeps desktop Tauri App in idle unopened-project state instead of requesting preview-homebrew", () => {
    const invokeCommand = vi.fn(async (_name: string) => {
      throw { code: "NOT_FOUND", message: "not found" };
    });
    const tauriClient: StudioClient = {
      mode: "tauri",
      listCommands: vi.fn(async () => []),
      invokeCommand,
      subscribeStudioEvents: vi.fn(() => vi.fn()),
    };

    render(<App client={tauriClient} />);

    // The welcome panel may list projects and base ROMs, but nothing may be opened on the user's behalf.
    expect(invokeCommand.mock.calls.map(([name]) => name)).toEqual([
      "project_list",
      "rom_library_list",
    ]);
    expect(screen.getByText(/No project open/i)).toBeTruthy();
  });

  const testProbe = {
    header: {
      platform_id: "gba",
      title: "CARTRIDGE_HB",
      game_code: "CHB0",
      maker_code: "00",
      version: 0,
      header_checksum_valid: true,
      rom_size: 256,
      sha256: "00".repeat(32),
    },
    layer: 1,
    profile_id: null,
    profile_title: null,
    downgrade_reason: "no profile",
    capabilities: [],
  };

  it("connects the desktop App to an imported ROM and keeps it when a later import fails", async () => {
    const preview = createPreviewStudioClient();
    let rejectImport = false;
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list" || name === "rom_library_list") {
          return { items: [], next_offset: null };
        }
        if (name === "rom_probe") return testProbe;
        if (name === "workspace_state_sync") return { ok: true };
        if (name !== "project_import") return preview.invokeCommand(name, params);
        if (rejectImport) throw { code: "INVALID_PARAMS", message: "ROM too small" };
        return preview.invokeCommand("project_get", {});
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);

    fireEvent.click(screen.getByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create project" }));
    expect(await screen.findByText(/CARTRIDGE_HB \(Preview\) · Original/)).toBeTruthy();

    rejectImport = true;
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    const libDialog = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(within(libDialog).getByRole("button", { name: "+ New Project" }));
    const newDialog = await screen.findByRole("dialog", { name: "New project" });
    fireEvent.click(within(newDialog).getByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await within(newDialog).findByRole("button", { name: "Create project" }));
    expect((await within(newDialog).findByRole("alert")).textContent).toContain("ROM too small");
    expect(screen.getByText(/CARTRIDGE_HB \(Preview\) · Original/)).toBeTruthy();
  });

  it("keeps the New project dialog up until a running import finishes, with no palette behind it", async () => {
    const preview = createPreviewStudioClient();
    let finishImport: () => void = () => {};
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list" || name === "rom_library_list") {
          return { items: [], next_offset: null };
        }
        if (name === "rom_probe") return testProbe;
        if (name === "workspace_state_sync") return { ok: true };
        if (name !== "project_import") return preview.invokeCommand(name, params);
        await new Promise<void>((resolve) => {
          finishImport = resolve;
        });
        return preview.invokeCommand("project_get", {});
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    const libDialog = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(within(libDialog).getByRole("button", { name: "+ New Project" }));
    const dialog = await screen.findByRole("dialog", { name: "New project" });

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Find a record"]')).toBeNull();

    fireEvent.click(within(dialog).getByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await within(dialog).findByRole("button", { name: "Create project" }));
    await act(async () => {});
    fireEvent.keyDown(dialog, { key: "Escape" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.getByRole("dialog", { name: "New project" })).toBeTruthy();

    finishImport();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByText(/CARTRIDGE_HB \(Preview\) · Original/)).toBeTruthy();
  });

  it("closes the Project library dialog from its Close button", async () => {
    const preview = createPreviewStudioClient();
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async () => ({ items: [], next_offset: null }),
    };
    render(<App client={client} />);
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("keeps focus in the drawer when a pick replaces the panel that had it", async () => {
    const preview = createPreviewStudioClient();
    const client: StudioClient = {
      ...preview,
      invokeCommand: async (name, params) => {
        if (name === "rom_read_region") return { ...params, bytes: Array(params.len).fill(0) };
        const raw = await preview.invokeCommand(name, params);
        if (name !== "project_get" && name !== "project_open") return raw;
        const capabilities = [{ kind: "hex_inspect", available: true, reason: null }];
        return { ...(raw as object), capabilities };
      },
    };
    render(<App client={client} />);
    fireEvent.click(await screen.findByRole("button", { name: "Bytes" }));
    const field = await screen.findByLabelText("Go to offset");
    field.focus();

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.click(await screen.findByRole("button", { name: /ROM Title Block/ }));
    await waitFor(() => expect(field.isConnected).toBe(false));
    const drawer = screen.getByRole("complementary", { name: "Records panel" });
    await waitFor(() => expect(document.activeElement).toBe(drawer));
  });

  it("moves focus into the workspace after a game is opened from the welcome screen", async () => {
    const preview = createPreviewStudioClient();
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list" || name === "rom_library_list") {
          return { items: [], next_offset: null };
        }
        if (name === "rom_probe") return testProbe;
        if (name === "workspace_state_sync") return { ok: true };
        return preview.invokeCommand(name === "project_import" ? "project_get" : name, params);
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);
    fireEvent.click(screen.getByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    const createBtn = await screen.findByRole("button", { name: "Create project" });
    createBtn.focus();
    fireEvent.click(createBtn);
    const chat = await screen.findByRole("main", { name: "Agent chat" });
    await waitFor(() => expect(document.activeElement).toBe(chat));
  });

  it("reconnects when the project that failed to load is opened again", async () => {
    const preview = createPreviewStudioClient();
    let broken = true;
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list" || name === "rom_library_list") {
          return { items: [], next_offset: null };
        }
        if (name === "rom_probe") return testProbe;
        if (name === "workspace_state_sync") return { ok: true };
        if (name === "project_import") return preview.invokeCommand("project_get", {});
        if (name === "project_get" && broken) throw { code: "INTERNAL", message: "db: locked" };
        return preview.invokeCommand(name, params);
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);
    fireEvent.click(screen.getByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create project" }));
    expect(await screen.findByText(/db: locked/)).toBeTruthy();

    broken = false;
    fireEvent.click(screen.getByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create project" }));
    expect(await screen.findByText(/CARTRIDGE_HB \(Preview\) · Original/)).toBeTruthy();
  });

  it("opens CommandPalette cleanly in idle state without triggering an effect loop", () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    // Store is intentionally idle (no project open).
    expect(store.getSnapshot().connection.status).toBe("idle");

    render(
      <CommandPalette
        open={true}
        client={client}
        state={store.getSnapshot()}
        onSelect={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByRole("dialog", { name: "Find a record" })).toBeTruthy();
    expect(screen.getByText("Open a game to search its records.")).toBeTruthy();
  });

  it("says why a game has no records to find, as the project reports it", async () => {
    const client = createPreviewStudioClient("unknown");
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);
    const state = store.getSnapshot();
    if (state.connection.status !== "ready") throw new Error("not connected");
    const reason =
      "Cartridge knows a different version of Lantern Keep. Start a project from that version to see its records";
    const capabilities = [{ kind: "entity_read" as const, available: false, reason }];
    const project = { ...state.connection.project, capabilities };
    render(
      <CommandPalette
        open={true}
        client={client}
        state={{ ...state, connection: { ...state.connection, project } }}
        onSelect={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    expect(await screen.findByText(new RegExp(`^${reason}. You can still play it`))).toBeTruthy();
    expect(screen.queryByText(/doesn't know this game/)).toBeNull();
  });

  it("traps Tab and Shift+Tab focus inside the open CommandPalette", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);

    render(
      <div>
        <button type="button">Background</button>
        <CommandPalette
          open={true}
          client={client}
          state={store.getSnapshot()}
          onSelect={vi.fn()}
          onClose={vi.fn()}
        />
      </div>,
    );

    const input = screen.getByRole("combobox", { name: "Search records" });
    await waitFor(() => {
      expect(screen.getByText("Salt Road Caravan")).toBeTruthy();
    });

    const lastOption = screen.getByRole("button", { name: /Salt Road Caravan/i });
    expect(document.activeElement).toBe(input);

    // Shift+Tab from input wraps to last option inside dialog.
    fireEvent.keyDown(input, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(lastOption);

    // Tab from last option wraps back to input.
    fireEvent.keyDown(lastOption, { key: "Tab" });
    expect(document.activeElement).toBe(input);

    // ArrowDown scrolls the newly active option into view.
    const secondOption = screen.getByRole("button", { name: /ROM Title Block/i });
    const scrollSpy = vi.fn();
    secondOption.scrollIntoView = scrollSpy;
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(scrollSpy).toHaveBeenCalledWith({ block: "nearest" });
  });

  it("wires kbui Toolbar without density toggle, preserves scheme attribute (Cobalt vs Smoke), and renders live Activity Status", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    const idleSnap = store.getSnapshot();

    const { container, rerender } = render(
      <Shell state={idleSnap} onOpenPalette={vi.fn()} onReconnect={vi.fn()} />,
    );

    const shell = container.querySelector(".ws-shell");
    expect(shell?.hasAttribute("data-density")).toBe(false);
    expect(shell?.getAttribute("data-scheme")).toBe("smoke");
    expect(screen.getByRole("toolbar", { name: "Project actions" })).toBeTruthy();
    expect(screen.getByRole("status")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Density|Compact|Comfortable/i })).toBeNull();

    await store.connect(PREVIEW_PROJECT_ID);
    const readySnap = store.getSnapshot();
    rerender(<Shell state={readySnap} onOpenPalette={vi.fn()} onReconnect={vi.fn()} />);
    expect(shell?.getAttribute("data-scheme")).toBe("cobalt");
  });

  it("collapses Activity tray by default, toggles accessibly, and preserves live StudioEvent updates arriving while collapsed", async () => {
    const client = createPreviewStudioClient();

    render(<App client={client} />);

    await screen.findByText("Game recognised");

    const toggleBtn = screen.getByRole("button", { name: /Activity/i });
    expect(toggleBtn.getAttribute("aria-expanded")).toBe("false");
    const controlsId = toggleBtn.getAttribute("aria-controls");
    expect(controlsId).toBeTruthy();
    const trayRegion = controlsId ? document.getElementById(controlsId) : null;
    expect(trayRegion).toBeTruthy();
    expect(trayRegion?.hidden).toBe(true);
    expect(toggleBtn.textContent).toBe("Activity");

    // Emit live events while the tray is collapsed; studioStore subscription must stay active.
    act(() => {
      client.emitPreviewEvent?.({
        seq: 1,
        project_id: PREVIEW_PROJECT_ID,
        kind: "project.opened",
        payload: { title: "CARTRIDGE_HB" },
        timestamp_ms: 1_700_000_000_000,
      });
      client.emitPreviewEvent?.({
        seq: 2,
        project_id: PREVIEW_PROJECT_ID,
        kind: "revision.committed",
        payload: { summary: "Updated starter stats" },
        timestamp_ms: 1_700_000_000_500,
      });
    });

    expect(toggleBtn.textContent).toBe("Activity (2)");
    expect(screen.queryByText("Updated starter stats")).toBeNull();

    // Expand tray: all events that arrived while collapsed appear immediately.
    fireEvent.click(toggleBtn);
    expect(toggleBtn.getAttribute("aria-expanded")).toBe("true");
    expect(trayRegion?.hidden).toBe(false);
    expect(screen.getByText("#0001")).toBeTruthy();
    expect(screen.getByText("#0002")).toBeTruthy();
    expect(screen.getByText("Updated starter stats")).toBeTruthy();

    // Collapse again.
    fireEvent.click(toggleBtn);
    expect(toggleBtn.getAttribute("aria-expanded")).toBe("false");
    expect(trayRegion?.hidden).toBe(true);
  });

  it("keeps project actions in the Project menu, and shows there when a resync is running", async () => {
    const store = createStudioStore(createPreviewStudioClient());
    await store.connect(PREVIEW_PROJECT_ID);
    const state = store.getSnapshot();
    if (state.connection.status !== "ready") throw new Error("Preview failed");
    const [onOpenProject, onLibrary, onExport, onOpen, onReconnect] = Array.from(
      { length: 5 },
      () => vi.fn(),
    );
    const shell = (resyncing: boolean) => (
      <Shell
        state={{ ...state, connection: { ...ready, resyncing } }}
        onOpenPalette={vi.fn()}
        onReconnect={onReconnect as () => void}
        onOpenProject={onOpenProject}
        onLibrary={onLibrary}
        exportPatchAction={{
          busy: false,
          disabled: false,
          reason: null,
          onExport: onExport as () => void,
        }}
        agent={{ status: null, onOpen: onOpen as () => void }}
      />
    );
    const ready = state.connection;
    const { rerender } = render(shell(false));
    const trigger = screen.getByRole("button", { name: "Project menu" });
    for (const [name, action] of [
      ["Open another game…", onOpenProject],
      ["Library", onLibrary],
      ["Export patch…", onExport],
      ["Agent settings…", onOpen],
      ["Refresh", onReconnect],
    ] as const) {
      expect(screen.queryByRole("menuitem", { name })).toBeNull();
      fireEvent.click(trigger);
      fireEvent.click(await screen.findByRole("menuitem", { name }));
      expect(action).toHaveBeenCalledTimes(1);
      await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    }
    expect(trigger.getAttribute("aria-busy")).toBe("false");
    rerender(shell(true));
    expect(trigger.getAttribute("aria-busy")).toBe("true");
  });
});
