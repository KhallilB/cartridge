// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { PREVIEW_PROJECT_ID, type StudioClient, createPreviewStudioClient } from "../ipc/client";
import type { ProjectSnapshot, ProposalSummary } from "../ipc/types";

beforeEach(() => {
  window.innerWidth = 1440;
});
afterEach(cleanup);

const offset = () => screen.findByLabelText<HTMLInputElement>(/^Offset/);
const prompt = () => screen.queryByRole("dialog", { name: "Discard unsaved edits?" });

async function pick(name: RegExp) {
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const palette = await screen.findByRole("dialog", { name: "Find a record" });
  fireEvent.click(await within(palette).findByRole("button", { name }));
}

async function editTitleBlock() {
  await pick(/ROM Title Block/);
  const field = await offset();
  field.focus();
  fireEvent.change(field, { target: { value: "200" } });
  await screen.findByText("1 change, not saved");
}

describe("leaving unsaved inspector edits", () => {
  it("asks before another entity replaces them, and keeps them unless told otherwise", async () => {
    render(<App client={createPreviewStudioClient()} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();

    await pick(/Header Entry Point/);
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(prompt()).toBeNull());
    const field = await offset();
    expect(field.value).toBe("200");
    await waitFor(() => expect(document.activeElement).toBe(field));
    expect(screen.getByRole("heading", { name: "ROM Title Block" })).toBeTruthy();

    await pick(/Header Entry Point/);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("heading", { name: /Header Entry Point/ })).toBeTruthy();
    expect(prompt()).toBeNull();
    expect(screen.queryByText("1 change, not saved")).toBeNull();
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Records" })),
    );
  });

  it("does not ask when nothing would be lost", async () => {
    render(<App client={createPreviewStudioClient()} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();

    await pick(/ROM Title Block/);
    expect(prompt()).toBeNull();
    expect((await offset()).value).toBe("200");

    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    await pick(/Header Entry Point/);
    expect(prompt()).toBeNull();
    expect(await screen.findByRole("heading", { name: /Header Entry Point/ })).toBeTruthy();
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
        if (name === "project_list" || name === "rom_library_list")
          return { items: [], next_offset: null };
        if (name === "rom_probe") {
          return {
            header: {
              platform_id: "gba",
              title: "HB",
              game_code: "HB00",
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
        }
        if (name === "project_import") return snapshot("p-2");
        if (name === "workspace_state_sync") return { ok: true };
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
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();

    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create project" }));
    const discard = await screen.findByRole("button", { name: "Discard edits" });
    expect(opened).not.toHaveBeenCalled();
    fireEvent.click(discard);
    await waitFor(() => expect(opened).toHaveBeenCalled());
  });

  const pending = (id: string, patch: object): ProposalSummary => ({
    id,
    project_id: PREVIEW_PROJECT_ID,
    request_id: `req-${id}`,
    expected_revision: 1,
    patch_json: JSON.stringify(patch),
    status: "pending",
    reject_reason: null,
    expires_at: Math.floor(Date.now() / 1000) + 300,
    created_at: Math.floor(Date.now() / 1000),
  });

  it("asks before a record opened from its saved edit in Changes replaces them", async () => {
    const preview = createPreviewStudioClient();
    const edit = pending("p-saved", {
      kind: "byte_patches",
      schema_id: "rom_sections",
      entity_id: "hdr-entry",
      fields: { offset: { kind: "u32", value: 4 } },
      patches: [{ offset: 0, bytes: [4] }],
    });
    const entry = (rev: number) => ({
      schema_id: "rom_sections",
      id: "hdr-entry",
      fields: { offset: { kind: "u32", value: rev === 0 ? 0 : 4 } },
    });
    const client: StudioClient = {
      ...preview,
      invokeCommand: async (name, params) => {
        if (name === "project_get") {
          const base = (await preview.invokeCommand(name, params)) as ProjectSnapshot;
          const capabilities = base.capabilities.map((c) =>
            c.kind === "byte_diff" ? { ...c, available: true } : c,
          );
          return { ...base, capabilities, project: { ...base.project, head_rev: 1 } };
        }
        if (name === "entity_get") {
          const base = (await preview.invokeCommand(name, { ...params, rev: 0 })) as object;
          return { ...base, rev: 1 };
        }
        if (name === "proposal_list") return [{ ...edit, status: "committed" }];
        if (name === "entity_get_batch") {
          const rev = Number(params.rev);
          return { project_id: params.project_id, rev, records: [entry(rev)] };
        }
        return preview.invokeCommand(name, params);
      },
    };
    render(<App client={client} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();
    fireEvent.click(screen.getByRole("button", { name: "Changes" }));
    const changes = screen.getByLabelText("Changes panel");
    fireEvent.click(await within(changes).findByRole("button", { name: /^Open .*hdr-entry/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("heading", { name: "Header Entry Point" })).toBeTruthy();
  });

  it.each([
    {
      action: "approving a suggestion for the open entity",
      proposal: pending("p-entity", {
        kind: "byte_patches",
        schema_id: "rom_sections",
        entity_id: "hdr-title",
        fields: { size: { kind: "u32", value: 12 } },
        patches: [{ offset: 160, bytes: [192, 0, 0, 0] }],
      }),
      place: "Records panel",
      button: "Approve",
    },
    {
      action: "approving a project-wide suggestion",
      proposal: pending("p-project", { kind: "revert_to_revision", target_revision: 0 }),
      place: "Agent chat",
      button: "Approve",
    },
    {
      action: "restoring an older version",
      proposal: null,
      place: "Changes panel",
      button: "Restore Original",
    },
  ])("asks before $action replaces them", async ({ proposal, place, button }) => {
    const preview = createPreviewStudioClient();
    const committed = vi.fn();
    const client: StudioClient = {
      ...preview,
      invokeCommand: async (name, params) => {
        if (name === "project_get") {
          const base = (await preview.invokeCommand(name, params)) as { project: object };
          return { ...base, project: { ...base.project, head_rev: 1 } };
        }
        if (name === "entity_get") {
          const base = (await preview.invokeCommand(name, { ...params, rev: 0 })) as object;
          return { ...base, rev: 1 };
        }
        if (name === "proposal_list") return proposal ? [proposal] : [];
        if (name === "changes_revert_propose") return { id: "p-undo" };
        if (name === "changes_commit") {
          committed(params.proposal_id);
          return { rev: 2 };
        }
        return preview.invokeCommand(name, params);
      },
    };
    render(<App client={client} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();
    if (place === "Changes panel") fireEvent.click(screen.getByRole("button", { name: "Changes" }));
    const panel = screen.getByLabelText(place);

    const proceed = await within(panel).findByRole<HTMLButtonElement>("button", { name: button });
    await waitFor(() => expect(proceed.disabled).toBe(false));
    fireEvent.click(proceed);
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(prompt()).toBeNull());
    expect(committed).not.toHaveBeenCalled();
    expect(screen.getByLabelText<HTMLInputElement>(/^Offset/).value).toBe("200");

    fireEvent.click(within(panel).getByRole("button", { name: button }));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(committed).toHaveBeenCalledTimes(1));
  });
});
