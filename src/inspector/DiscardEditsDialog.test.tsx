// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { type StudioClient, createPreviewStudioClient } from "../ipc/client";

afterEach(cleanup);

const offset = () => screen.findByLabelText<HTMLInputElement>(/^Offset/);
const prompt = () => screen.queryByRole("dialog", { name: "Discard unsaved edits?" });

async function pick(name: RegExp) {
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const palette = await screen.findByRole("dialog", { name: "Command palette" });
  fireEvent.click(await within(palette).findByRole("button", { name }));
}

async function editTitleBlock() {
  await pick(/ROM Title Block/);
  const field = await offset();
  field.focus();
  fireEvent.change(field, { target: { value: "200" } });
  await screen.findByText("1 unsaved");
}

describe("leaving unsaved inspector edits", () => {
  it("asks before another entity replaces them, and keeps them unless told otherwise", async () => {
    render(<App client={createPreviewStudioClient()} />);
    await screen.findByRole("tab", { name: "Inspector" });
    await editTitleBlock();

    await pick(/Header Entry Point/);
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(prompt()).toBeNull());
    const field = await offset();
    expect(field.value).toBe("200");
    await waitFor(() => expect(document.activeElement).toBe(field));
    expect(screen.getByText(/rom_sections#hdr-title · r0/)).toBeTruthy();

    await pick(/Header Entry Point/);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByText(/rom_sections#hdr-entry · r0/)).toBeTruthy();
    expect(prompt()).toBeNull();
    expect(screen.queryByText("1 unsaved")).toBeNull();
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Inspector" })),
    );
  });

  it("does not ask when nothing would be lost", async () => {
    render(<App client={createPreviewStudioClient()} />);
    await screen.findByRole("tab", { name: "Inspector" });
    await editTitleBlock();

    await pick(/ROM Title Block/);
    expect(prompt()).toBeNull();
    expect((await offset()).value).toBe("200");

    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    await pick(/Header Entry Point/);
    expect(prompt()).toBeNull();
    expect(await screen.findByText(/rom_sections#hdr-entry · r0/)).toBeTruthy();
  });

  it("asks before another project replaces them", async () => {
    const preview = createPreviewStudioClient();
    const opened = vi.fn();
    const snapshot = async (id: unknown) => {
      const base = (await preview.invokeCommand("project_get", {})) as { project: object };
      return { ...base, project: { ...base.project, id } };
    };
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list") return [];
        if (name === "project_import") return snapshot("p-2");
        if (name === "project_get" && params.project_id === "p-2") {
          opened();
          return snapshot("p-2");
        }
        return preview.invokeCommand(name, params);
      },
    };
    const start = (await preview.invokeCommand("project_get", {})) as { project: { id: string } };
    render(
      <App client={client} initialProjectId={start.project.id} pickRom={async () => "/b.gba"} />,
    );
    await screen.findByRole("tab", { name: "Inspector" });
    await editTitleBlock();

    fireEvent.click(screen.getByRole("button", { name: /Project menu:/i }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open / Switch Project…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Open a ROM" }));
    const discard = await screen.findByRole("button", { name: "Discard edits" });
    expect(opened).not.toHaveBeenCalled();
    fireEvent.click(discard);
    await waitFor(() => expect(opened).toHaveBeenCalled());
  });
});
