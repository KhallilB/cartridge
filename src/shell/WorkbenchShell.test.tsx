// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
    const invokeCommand = vi.fn(async () => {
      throw { code: "NOT_FOUND", message: "not found" };
    });
    const tauriClient: StudioClient = {
      mode: "tauri",
      listCommands: vi.fn(async () => []),
      invokeCommand,
      subscribeStudioEvents: vi.fn(() => vi.fn()),
    };

    render(<App client={tauriClient} />);

    expect(invokeCommand).not.toHaveBeenCalled();
    expect(screen.getByText(/No project open/i)).toBeTruthy();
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
