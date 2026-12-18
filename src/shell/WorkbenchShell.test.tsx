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
    expect(screen.getByRole("complementary", { name: "Emulator and Activity" })).toBeTruthy();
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

    // The welcome panel may list projects, but nothing may be opened on the user's behalf.
    expect(invokeCommand.mock.calls.map(([name]) => name)).toEqual(["project_list"]);
    expect(screen.getByText(/No project open/i)).toBeTruthy();
  });

  it("connects the desktop App to an imported ROM and keeps it when a later import fails", async () => {
    const preview = createPreviewStudioClient();
    let rejectImport = false;
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list") return [];
        if (name !== "project_import") return preview.invokeCommand(name, params);
        if (rejectImport) throw { code: "INVALID_PARAMS", message: "ROM too small" };
        return preview.invokeCommand("project_get", {});
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);

    fireEvent.click(screen.getByRole("button", { name: "Open a ROM" }));
    expect(await screen.findByText(/CARTRIDGE_HB \(Preview\) · r0/)).toBeTruthy();

    rejectImport = true;
    fireEvent.click(screen.getByRole("button", { name: "Open…" }));
    const dialog = await screen.findByRole("dialog", { name: "Open a project" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Open a ROM" }));
    expect((await within(dialog).findByRole("alert")).textContent).toContain("ROM too small");
    expect(screen.getByText(/CARTRIDGE_HB \(Preview\) · r0/)).toBeTruthy();
  });

  it("keeps the Open dialog up until a running import finishes, with no palette behind it", async () => {
    const preview = createPreviewStudioClient();
    let finishImport: () => void = () => {};
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list") return [];
        if (name !== "project_import") return preview.invokeCommand(name, params);
        await new Promise<void>((resolve) => {
          finishImport = resolve;
        });
        return preview.invokeCommand("project_get", {});
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);
    fireEvent.click(screen.getByRole("button", { name: "Open…" }));
    const dialog = await screen.findByRole("dialog", { name: "Open a project" });

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Command palette"]')).toBeNull();

    fireEvent.click(within(dialog).getByRole("button", { name: "Open a ROM" }));
    await act(async () => {});
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(screen.getByRole("dialog", { name: "Open a project" })).toBeTruthy();

    finishImport();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByText(/CARTRIDGE_HB \(Preview\) · r0/)).toBeTruthy();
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

  it("reconnects when the project that failed to load is opened again", async () => {
    const preview = createPreviewStudioClient();
    let broken = true;
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list") return [];
        if (name === "project_import") return preview.invokeCommand("project_get", {});
        if (name === "project_get" && broken) throw { code: "INTERNAL", message: "db: locked" };
        return preview.invokeCommand(name, params);
      },
    };
    render(<App client={client} pickRom={async () => "/games/hack.gba"} />);
    fireEvent.click(screen.getByRole("button", { name: "Open a ROM" }));
    expect(await screen.findByText(/Load error: db: locked/)).toBeTruthy();

    broken = false;
    fireEvent.click(await screen.findByRole("button", { name: "Open a ROM" }));
    expect(await screen.findByText(/CARTRIDGE_HB \(Preview\) · r0/)).toBeTruthy();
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

  it("wires kbui Toolbar, density toggle (data-density), scheme attribute (Cobalt vs Smoke), and live Activity Status", async () => {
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
    expect(shell?.getAttribute("data-density")).toBe("comfortable");
    expect(shell?.getAttribute("data-scheme")).toBe("smoke");
    expect(screen.getByRole("toolbar", { name: "Workbench actions" })).toBeTruthy();
    expect(screen.getByRole("status")).toBeTruthy();

    const densityBtn = screen.getByRole("button", { name: /Density/i });
    expect(densityBtn.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(densityBtn);
    expect(shell?.getAttribute("data-density")).toBe("compact");
    expect(densityBtn.getAttribute("aria-pressed")).toBe("true");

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
});
