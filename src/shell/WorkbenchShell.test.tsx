// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { PREVIEW_PROJECT_ID, type StudioClient, createPreviewStudioClient } from "../ipc/client";
import { createStudioStore } from "../state/studioStore";
import { ActivityStrip } from "./ActivityStrip";
import { CommandPalette } from "./CommandPalette";
import { WorkbenchShell } from "./WorkbenchShell";

afterEach(() => {
  cleanup();
});

describe("WorkbenchShell, CommandPalette, and ActivityStrip", () => {
  it("renders fixed 3-pane landmarks, composable slots, and capability status bar", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);

    render(
      <WorkbenchShell
        state={store.getSnapshot()}
        onOpenPalette={vi.fn()}
        onReconnect={vi.fn()}
        explorer={<p>Explorer slot</p>}
        workspace={<p>Workspace slot</p>}
        emulator={<p>Emulator slot</p>}
        activity={<ActivityStrip state={store.getSnapshot()} />}
      />,
    );

    expect(screen.getByRole("navigation", { name: "Explorer" })).toBeTruthy();
    expect(screen.getByRole("main", { name: "Workspace" })).toBeTruthy();
    const emulatorAside = screen.getByRole("complementary", { name: "Emulator" });
    expect(emulatorAside).toBeTruthy();
    expect(emulatorAside.querySelector(".wb-activity-well")).toBeNull();
    expect(screen.getByText("Explorer slot")).toBeTruthy();
    expect(screen.getByText("Workspace slot")).toBeTruthy();
    expect(screen.getByText("Emulator slot")).toBeTruthy();
    expect(screen.getByText(/clean-room-preview/i)).toBeTruthy();
  });

  it("opens Cmd+K palette, searches entities via entity_search, selects with keyboard, and restores focus on Escape", async () => {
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

    const dialog = screen.getByRole("dialog", { name: "Command palette" });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    const input = screen.getByRole("combobox", { name: "Search entities" });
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

    const { rerender } = render(<ActivityStrip state={store.getSnapshot()} />);
    expect(screen.getByText(/No studio events yet/i)).toBeTruthy();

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

    rerender(<ActivityStrip state={store.getSnapshot()} />);
    expect(screen.getByText("#0001")).toBeTruthy();
    expect(screen.getByText("#0002")).toBeTruthy();
    expect(screen.getByText("Inspecting header title")).toBeTruthy();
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
    fireEvent.click(screen.getByRole("button", { name: /Project menu:/i }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open / Switch Project…" }));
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
    fireEvent.click(screen.getByRole("button", { name: /Project menu:/i }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open / Switch Project…" }));
    const libDialog = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(within(libDialog).getByRole("button", { name: "+ New Project" }));
    const dialog = await screen.findByRole("dialog", { name: "New project" });

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Command palette"]')).toBeNull();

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
    fireEvent.click(screen.getByRole("button", { name: /Project menu:/i }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open / Switch Project…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("returns to the Inspector tab when an entity is picked from the palette", async () => {
    render(<App client={createPreviewStudioClient()} />);
    const bytesTab = await screen.findByRole("tab", { name: "Bytes" });
    bytesTab.focus();
    fireEvent.click(bytesTab);
    expect(screen.getByText(/browser preview has no ROM/)).toBeTruthy();

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.click(await screen.findByRole("button", { name: /ROM Title Block/ }));
    await waitFor(() => expect(document.activeElement).toBe(bytesTab));
    expect(screen.getByRole("tab", { name: "Inspector" }).getAttribute("aria-selected")).toBe(
      "true",
    );
  });

  it("moves focus to the Inspector tab when the pick closes the panel that had it", async () => {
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
    fireEvent.click(await screen.findByRole("tab", { name: "Bytes" }));
    const field = await screen.findByLabelText("Go to offset");
    field.focus();

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    fireEvent.click(await screen.findByRole("button", { name: /ROM Title Block/ }));
    await waitFor(() => expect(field.isConnected).toBe(false));
    expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Inspector" }));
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
    const inspectorTab = await screen.findByRole("tab", { name: "Inspector" });
    await waitFor(() => expect(document.activeElement).toBe(inspectorTab));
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
    expect(await screen.findByText(/Load error: db: locked/)).toBeTruthy();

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

    expect(screen.getByRole("dialog", { name: "Command palette" })).toBeTruthy();
    expect(screen.getByText(/No entity schemas available/i)).toBeTruthy();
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

    const input = screen.getByRole("combobox", { name: "Search entities" });
    await waitFor(() => {
      expect(screen.getByText("Header Complement Check")).toBeTruthy();
    });

    const lastOption = screen.getByRole("button", { name: /Header Complement Check/i });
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
      <WorkbenchShell
        state={idleSnap}
        onOpenPalette={vi.fn()}
        onReconnect={vi.fn()}
        activity={<ActivityStrip state={idleSnap} />}
      />,
    );

    const shell = container.querySelector(".wb-shell");
    expect(shell?.hasAttribute("data-density")).toBe(false);
    expect(shell?.getAttribute("data-scheme")).toBe("smoke");
    expect(screen.getByRole("toolbar", { name: "Workbench actions" })).toBeTruthy();
    expect(screen.getByRole("status")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Density|Compact|Comfortable/i })).toBeNull();

    await store.connect(PREVIEW_PROJECT_ID);
    const readySnap = store.getSnapshot();
    rerender(
      <WorkbenchShell
        state={readySnap}
        onOpenPalette={vi.fn()}
        onReconnect={vi.fn()}
        activity={<ActivityStrip state={readySnap} />}
      />,
    );
    expect(shell?.getAttribute("data-scheme")).toBe("cobalt");
  });

  it("renders Resync as an icon-only button with tooltip and reflects live resyncing state", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);
    const readySnap = store.getSnapshot();
    const onReconnect = vi.fn();

    const { rerender } = render(
      <WorkbenchShell state={readySnap} onOpenPalette={vi.fn()} onReconnect={onReconnect} />,
    );

    const resyncBtn = screen.getByRole("button", { name: "Resync workspace" });
    expect(resyncBtn.textContent?.trim()).toBe("");
    const icon = resyncBtn.querySelector("svg");
    expect(icon?.getAttribute("aria-hidden")).toBe("true");
    expect(resyncBtn.getAttribute("aria-busy")).toBeNull();

    fireEvent.click(resyncBtn);
    expect(onReconnect).toHaveBeenCalledTimes(1);

    fireEvent.focus(resyncBtn);
    await waitFor(() => {
      expect(screen.getByText("Resync workspace")).toBeTruthy();
    });

    if (readySnap.connection.status !== "ready") {
      throw new Error("Expected ready connection snapshot");
    }
    const resyncingSnap = {
      ...readySnap,
      connection: { ...readySnap.connection, resyncing: true },
    };
    rerender(
      <WorkbenchShell state={resyncingSnap} onOpenPalette={vi.fn()} onReconnect={onReconnect} />,
    );
    expect(screen.getByRole("button", { name: "Resync workspace" }).getAttribute("aria-busy")).toBe(
      "true",
    );

    const loadingSnap = {
      ...readySnap,
      connection: { status: "loading" as const, projectId: PREVIEW_PROJECT_ID },
    };
    rerender(
      <WorkbenchShell state={loadingSnap} onOpenPalette={vi.fn()} onReconnect={onReconnect} />,
    );
    expect(screen.getByRole("button", { name: "Resync workspace" }).getAttribute("aria-busy")).toBe(
      "true",
    );
  });

  it("collapses Activity tray by default, toggles accessibly, and preserves live StudioEvent updates arriving while collapsed", async () => {
    const client = createPreviewStudioClient();

    render(<App client={client} />);

    await waitFor(() => {
      expect(screen.getByText(/clean-room-preview/i)).toBeTruthy();
    });

    const toggleBtn = screen.getByRole("button", { name: /Activity/i });
    expect(toggleBtn.getAttribute("aria-expanded")).toBe("false");
    const controlsId = toggleBtn.getAttribute("aria-controls");
    expect(controlsId).toBeTruthy();
    const trayRegion = controlsId ? document.getElementById(controlsId) : null;
    expect(trayRegion).toBeTruthy();
    expect(trayRegion?.hidden).toBe(true);
    expect(screen.getByRole("status").textContent).toContain("seq 0");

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

    expect(screen.getByRole("status").textContent).toContain("seq 2");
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

  it("organizes the topbar into 3 zones with project actions tucked inside the Project menu", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);
    const onOpenProject = vi.fn();
    const onExportPatch = vi.fn();
    const onOpenMcp = vi.fn();
    const onReconnect = vi.fn();

    render(
      <WorkbenchShell
        state={store.getSnapshot()}
        onOpenPalette={vi.fn()}
        onReconnect={onReconnect}
        onOpenProject={onOpenProject}
        exportPatchAction={{
          busy: false,
          disabled: false,
          reason: null,
          onExport: onExportPatch,
        }}
        onOpenMcp={onOpenMcp}
      />,
    );

    // Low-frequency actions are no longer cluttering the topbar directly.
    expect(screen.queryByRole("button", { name: "Open…" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Export patch…" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Connect MCP…" })).toBeNull();

    // Opening the Project menu exposes Open/Switch, Export patch, Connect MCP, and Resync.
    const projectTrigger = screen.getByRole("button", { name: /Project menu:/i });
    fireEvent.click(projectTrigger);

    const openItem = await screen.findByRole("menuitem", { name: "Open / Switch Project…" });
    const exportItem = screen.getByRole("menuitem", { name: "Export patch…" });
    const mcpItem = screen.getByRole("menuitem", { name: "Connect MCP…" });
    const resyncItem = screen.getByRole("menuitem", { name: "Resync workspace" });

    fireEvent.click(openItem);
    expect(onOpenProject).toHaveBeenCalledTimes(1);

    fireEvent.click(projectTrigger);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Export patch…" }));
    expect(onExportPatch).toHaveBeenCalledTimes(1);

    fireEvent.click(projectTrigger);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Connect MCP…" }));
    expect(onOpenMcp).toHaveBeenCalledTimes(1);

    fireEvent.click(projectTrigger);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Resync workspace" }));
    expect(onReconnect).toHaveBeenCalledTimes(1);

    expect(exportItem).toBeTruthy();
    expect(mcpItem).toBeTruthy();
    expect(resyncItem).toBeTruthy();
  });

  it("toggles explorer and emulator panes via toolbar, Cmd/Ctrl+B, and Cmd/Ctrl+E, suppressed in dialogs", async () => {
    const { container } = render(<App client={createPreviewStudioClient()} />);
    await waitFor(() => expect(container.querySelector(".wb-shell")).not.toBeNull());
    const shell = container.querySelector(".wb-shell") as HTMLElement;
    const explorerBtn = screen.getByRole("button", { name: "Toggle explorer" });
    const emulatorBtn = screen.getByRole("button", { name: "Toggle emulator" });

    expect(shell.getAttribute("data-explorer-open")).toBe("true");
    expect(shell.getAttribute("data-emulator-open")).toBe("true");
    expect(explorerBtn.getAttribute("aria-pressed")).toBe("true");
    expect(emulatorBtn.getAttribute("aria-pressed")).toBe("true");

    // Toolbar clicks toggle visibility state.
    fireEvent.click(explorerBtn);
    expect(shell.getAttribute("data-explorer-open")).toBe("false");
    expect(explorerBtn.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(emulatorBtn);
    expect(shell.getAttribute("data-emulator-open")).toBe("false");
    expect(emulatorBtn.getAttribute("aria-pressed")).toBe("false");

    // Cmd/Ctrl+B and Cmd/Ctrl+E restore and toggle again.
    fireEvent.keyDown(window, { key: "b", metaKey: true });
    expect(shell.getAttribute("data-explorer-open")).toBe("true");
    fireEvent.keyDown(window, { key: "e", ctrlKey: true });
    expect(shell.getAttribute("data-emulator-open")).toBe("true");
    fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    expect(shell.getAttribute("data-explorer-open")).toBe("false");
    fireEvent.keyDown(window, { key: "e", metaKey: true });
    expect(shell.getAttribute("data-emulator-open")).toBe("false");

    // Shortcuts are suppressed while a dialog (CommandPalette) is open.
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const paletteInput = await screen.findByRole("combobox", { name: "Search entities" });
    fireEvent.keyDown(paletteInput, { key: "b", metaKey: true });
    fireEvent.keyDown(paletteInput, { key: "e", ctrlKey: true });
    expect(shell.getAttribute("data-explorer-open")).toBe("false");
    expect(shell.getAttribute("data-emulator-open")).toBe("false");
  });
});
