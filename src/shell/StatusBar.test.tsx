// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { PREVIEW_PROJECT_ID, createPreviewStudioClient } from "../ipc/client";
import type { CapabilityKind } from "../ipc/types";
import { createStudioStore } from "../state/studioStore";
import { WorkbenchShell, type WorkbenchShellProps } from "./WorkbenchShell";
import { useWorkspaceLayout } from "./useWorkspaceLayout";

const shellClient = createPreviewStudioClient();
function Shell(props: Omit<WorkbenchShellProps, "layout" | "client">) {
  return <WorkbenchShell {...props} client={shellClient} layout={useWorkspaceLayout()} />;
}

beforeEach(() => {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

async function mount(unknown = false) {
  const store = createStudioStore(createPreviewStudioClient());
  await store.connect(PREVIEW_PROJECT_ID);
  const state = store.getSnapshot();
  const connection = state.connection;
  if (connection.status !== "ready") throw new Error("Preview failed");
  const capabilities = unknown
    ? [{ kind: "tile_tools" as CapabilityKind, available: false, reason: "No adapter" }]
    : connection.project.capabilities;
  return render(
    <Shell
      state={{
        ...state,
        connection: { ...connection, project: { ...connection.project, capabilities } },
      }}
      onOpenPalette={vi.fn()}
      onReconnect={vi.fn()}
    />,
  );
}

it("explains unavailable capabilities on focus without a native title", async () => {
  const { container } = await mount();
  expect(container.querySelector("footer [title]")).toBeNull();
  const chip = screen.getByText("No maps").closest("[tabindex]") as HTMLElement;
  expect(chip.getAttribute("aria-description")).toContain("no map adapter in preview");
  act(() => chip.focus());
  expect(await screen.findByText("no map adapter in preview")).toBeTruthy();
});

it("shows the reported reason for unfamiliar capabilities", async () => {
  await mount(true);
  const chip = screen.getByText(/No tile tools/).closest("[tabindex]") as HTMLElement;
  act(() => chip.focus());
  expect(await screen.findByText("No adapter")).toBeTruthy();
});

it("persists a motion override and returns to system settings", async () => {
  const { container, unmount } = await mount();
  fireEvent.click(screen.getByRole("button", { name: "Reduce motion" }));
  expect(container.firstElementChild?.getAttribute("data-motion")).toBe("reduced");
  // Dialogs, menus and toasts mount on body, outside the shell.
  expect(document.documentElement.getAttribute("data-motion")).toBe("reduced");
  unmount();
  await mount();
  fireEvent.click(screen.getByRole("button", { name: "Enable motion", pressed: true }));
  expect(localStorage.getItem("cartridge.ui.motion")).toBe("auto");
  expect(document.documentElement.getAttribute("data-motion")).toBe("auto");
});

it("follows live system changes if the stored override is invalid", async () => {
  const media = Object.assign(new EventTarget(), { matches: true });
  vi.stubGlobal("matchMedia", () => media);
  localStorage.setItem("cartridge.ui.motion", "on");
  const { container } = await mount();
  expect(container.firstElementChild?.getAttribute("data-motion")).toBe("reduced");
  media.matches = false;
  act(() => {
    media.dispatchEvent(new Event("change"));
  });
  expect(container.firstElementChild?.getAttribute("data-motion")).not.toBe("reduced");
});
