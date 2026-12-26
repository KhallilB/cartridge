// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { PREVIEW_PROJECT_ID, createPreviewStudioClient } from "../ipc/client";
import type { ProposalSummary, StudioEvent } from "../ipc/types";
import { createStudioStore } from "../state/studioStore";
import { createFakeStudio } from "../testing/fakeStudio";

beforeEach(() => {
  window.innerWidth = 1440;
});
afterEach(cleanup);

const drawer = () => within(screen.getByRole("complementary", { name: / panel$/ }));

function makeFocusEvent(seq: number, entityId: string, summary: string): StudioEvent {
  return {
    seq,
    project_id: PREVIEW_PROJECT_ID,
    kind: "agent.focus",
    payload: { entity_type: "rom_sections", entity_id: entityId, summary },
    timestamp_ms: 1_900_000 + seq,
  };
}

describe("Follow agent mode", () => {
  it("tracks agent.focus, and leaves the selection to whoever finds out where it is", async () => {
    const client = createPreviewStudioClient();
    const store = createStudioStore(client);
    await store.connect(PREVIEW_PROJECT_ID);

    client.emitPreviewEvent?.(makeFocusEvent(1, "hdr-title", "Checking title offset"));
    expect(store.getSnapshot().agentFocus?.entityId).toBe("hdr-title");
    expect(store.getSnapshot().selection).toBeNull();

    store.setFollowAgent(true);
    expect(store.getSnapshot().followAgent).toBe(true);
    client.emitPreviewEvent?.(makeFocusEvent(2, "hdr-checksum", "Checking checksum"));
    expect(store.getSnapshot().agentFocus?.entityId).toBe("hdr-checksum");
    expect(store.getSnapshot().selection).toBeNull();
    store.selectForAgent({ schemaId: "rom_sections", entityId: "hdr-checksum" });
    expect(store.getSnapshot().selection?.entityId).toBe("hdr-checksum");
  });

  it("highlights active entity with pulsing Agent badge and completes E2E propose -> approve -> rewind flow", async () => {
    const base = createPreviewStudioClient();
    let rev = 1;
    let proposals: ProposalSummary[] = [
      {
        id: "prop-agent-1",
        project_id: PREVIEW_PROJECT_ID,
        request_id: "req-agent-1",
        expected_revision: 1,
        patch_json: JSON.stringify({
          kind: "byte_patches",
          schema_id: "rom_sections",
          entity_id: "hdr-title",
          fields: { offset: { kind: "u32", value: 192 } },
          patches: [{ offset: 160, bytes: [192, 0, 0, 0] }],
        }),
        status: "pending",
        reject_reason: null,
        expires_at: Math.floor(Date.now() / 1000) + 300,
        created_at: Math.floor(Date.now() / 1000),
      },
    ];
    let currentOffset = 160;
    const invokeSpy = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "project_get") {
        const snap = (await base.invokeCommand(name, params)) as Record<string, unknown>;
        const proj = snap.project as Record<string, unknown>;
        return { ...snap, project: { ...proj, head_rev: rev } };
      }
      if (name === "proposal_list") return proposals;
      if (name === "entity_get") {
        return {
          project_id: PREVIEW_PROJECT_ID,
          rev,
          record: {
            schema_id: "rom_sections",
            id: String(params.entity_id ?? "hdr-title"),
            fields: { offset: { kind: "u32", value: currentOffset } },
          },
        };
      }
      if (name === "changes_commit") {
        rev += 1;
        if (params.proposal_id === "prop-agent-1") {
          currentOffset = 192;
          proposals = [];
        } else {
          currentOffset = 160;
        }
        return { rev };
      }
      if (name === "changes_revert_propose") {
        return { id: "prop-revert-e2e" };
      }
      return base.invokeCommand(name, params);
    });

    const client = { ...base, invokeCommand: invokeSpy };
    const { container } = render(<App client={client} />);

    const followToggle = await screen.findByRole("button", { name: "Follow agent" });
    fireEvent.click(followToggle);

    client.emitPreviewEvent?.(makeFocusEvent(1, "hdr-title", "Editing title offset"));

    await waitFor(() =>
      expect(container.querySelector('[data-agent-focused="true"]')).not.toBeNull(),
    );
    expect(screen.getByText("Agent")).toBeTruthy();

    const approve = drawer().getByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith("changes_commit", {
        project_id: PREVIEW_PROJECT_ID,
        proposal_id: "prop-agent-1",
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "Changes" }));
    const rewindBtn = await screen.findByRole("button", { name: "Restore v1" });
    fireEvent.click(rewindBtn);

    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith(
        "changes_revert_propose",
        expect.objectContaining({
          project_id: PREVIEW_PROJECT_ID,
          target_revision: 1,
          expected_revision: 2,
        }),
      );
      expect(invokeSpy).toHaveBeenCalledWith("changes_commit", {
        project_id: PREVIEW_PROJECT_ID,
        proposal_id: "prop-revert-e2e",
      });
    });
  });

  it("heads the record with its own name, and keeps the agent's note in the activity list", async () => {
    const { client, emit } = createFakeStudio();
    render(<App client={client} initialProjectId="fake-dungeon" />);
    fireEvent.click(await screen.findByRole("button", { name: "Follow agent" }));
    const summary = "Too strong for the second room";
    act(() => emit("agent.focus", { entity_type: "enemies", entity_id: "2", summary }));
    expect(await screen.findByRole("heading", { name: "Clay Knight" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: summary })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /^Activity/ }));
    const activity = within(screen.getByRole("region", { name: "Activity log" }));
    expect(activity.getByText(summary)).toBeTruthy();
  });

  it("heads a record with the name the list shows when the record holds no name", async () => {
    const { client, emit } = createFakeStudio();
    render(<App client={client} initialProjectId="fake-dungeon" />);
    fireEvent.click(await screen.findByRole("button", { name: "Follow agent" }));
    act(() => emit("agent.focus", { entity_type: "rooms", entity_id: "2", summary: "" }));
    expect(await screen.findByRole("heading", { name: "Kiln" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Rooms 2" })).toBeNull();
  });

  it("guards unsaved edits against Follow agent navigation and offers project-wide replace_rom in the chat", async () => {
    const base = createPreviewStudioClient();
    const replaceProp: ProposalSummary = {
      id: "prop-bps-l1",
      project_id: PREVIEW_PROJECT_ID,
      request_id: "req-bps-l1",
      expected_revision: 0,
      patch_json: JSON.stringify({
        kind: "replace_rom",
        blob_sha256: "c".repeat(64),
        source_rev: 0,
        changed_bytes: 512,
        capabilities_lost: ["entity_edit"],
      }),
      status: "pending",
      reject_reason: null,
      expires_at: Math.floor(Date.now() / 1000) + 300,
      created_at: Math.floor(Date.now() / 1000),
    };
    const invokeSpy = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "proposal_list") return [replaceProp];
      if (name === "changes_reject") return { id: params.proposal_id, status: "rejected" };
      return base.invokeCommand(name, params);
    });
    const client = { ...base, invokeCommand: invokeSpy };
    render(<App client={client} />);

    // Project-wide replace_rom proposal is visible with no entity selected.
    const chat = await screen.findByRole("main", { name: "Agent chat" });
    expect(await within(chat).findByText(/512 bytes changed/)).toBeTruthy();
    fireEvent.click(within(chat).getByRole("button", { name: "Reject" }));
    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith("changes_reject", {
        project_id: PREVIEW_PROJECT_ID,
        proposal_id: "prop-bps-l1",
        reason: "Rejected by user",
      });
    });

    // Enable Follow agent, jump to hdr-title, make an unsaved edit, then receive another focus.
    const followToggle = screen.getByRole("button", { name: "Follow agent" });
    fireEvent.click(followToggle);
    client.emitPreviewEvent?.(makeFocusEvent(1, "hdr-title", "Title"));
    const offsetInput = await screen.findByLabelText("Offset");
    fireEvent.change(offsetInput, { target: { value: "170" } });

    // Incoming agent.focus while dirty must not discard the unsaved edit.
    client.emitPreviewEvent?.(makeFocusEvent(2, "hdr-checksum", "Checksum"));
    expect((screen.getByLabelText("Offset") as HTMLInputElement).value).toBe("170");
    expect(drawer().getByRole("heading", { name: "Game title" })).toBeTruthy();

    // Toggling Follow agent off then back on asks before discarding unsaved edits.
    fireEvent.click(followToggle);
    fireEvent.click(followToggle);
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("keeps receiving agent events while an approval refreshes the project", async () => {
    const base = createPreviewStudioClient();
    const committed = vi.fn();
    let subscriptions = 0;
    const client = {
      ...base,
      // A second Tauri listen() takes time to attach, and events before then are lost.
      subscribeStudioEvents: (...args: Parameters<typeof base.subscribeStudioEvents>) =>
        subscriptions++ === 0 ? base.subscribeStudioEvents(...args) : () => {},
      invokeCommand: async (name: string, params: Record<string, unknown>) => {
        if (name === "proposal_list")
          return [
            {
              id: "prop-restore",
              project_id: PREVIEW_PROJECT_ID,
              request_id: "req-restore",
              expected_revision: 0,
              patch_json: JSON.stringify({ kind: "revert_to_revision", target_revision: 0 }),
              status: committed.mock.calls.length > 0 ? "committed" : "pending",
              reject_reason: null,
              expires_at: Math.floor(Date.now() / 1000) + 300,
              created_at: Math.floor(Date.now() / 1000),
            },
          ];
        if (name === "changes_commit") {
          committed();
          return { rev: 1 };
        }
        return base.invokeCommand(name, params);
      },
    };
    render(<App client={client} />);
    fireEvent.click(await screen.findByRole("button", { name: "Approve" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Approve" })).toBeNull());

    client.emitPreviewEvent?.(makeFocusEvent(1, "hdr-title", "Still working"));
    expect(await screen.findByRole("button", { name: "Activity (1)" })).toBeTruthy();
  });
});
