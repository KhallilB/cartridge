// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentAccess, StudioClient } from "../ipc/client";
import type { AgentTurnReply, ProposalSummary, StudioEvent } from "../ipc/types";
import { AgentChatPane } from "./AgentChatPane";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makeAgent(overrides: Partial<AgentAccess> = {}): AgentAccess {
  return {
    configure: vi.fn(async (input) => ({
      configured: true,
      provider: input.provider,
      model: input.model,
      base_url: input.base_url ?? null,
      has_key: true,
    })),
    status: vi.fn(async () => ({
      configured: true,
      provider: "anthropic" as const,
      model: "claude-sonnet-4",
      base_url: null,
      has_key: true,
    })),
    testConnection: vi.fn(async () => ({
      ok: true,
      provider: "anthropic" as const,
      model: "claude-sonnet-4",
    })),
    sendMessage: vi.fn(async () => ({ turn_id: "turn-1", content: "Done", tool_calls: 0 })),
    cancelTurn: vi.fn(async () => true),
    newChat: vi.fn(async () => {}),
    ...overrides,
  };
}

function makeClient(agent: AgentAccess, invoke?: StudioClient["invokeCommand"]): StudioClient {
  return {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: invoke ?? vi.fn(async () => ({ rev: 3 })),
    subscribeStudioEvents: () => () => {},
    agent,
  };
}

const makeProp = (id: string, entityId: string, val: number): ProposalSummary => ({
  id,
  project_id: "proj-1",
  request_id: `req-${id}`,
  expected_revision: 1,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    schema_id: "stats",
    entity_id: entityId,
    fields: { hp: { kind: "u16", value: val } },
    patches: [{ offset: 16, bytes: [val, 0] }],
  }),
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 100,
});

const ev = (seq: number, kind: string, payload: unknown): StudioEvent => ({
  seq,
  project_id: "proj-1",
  kind,
  payload,
  timestamp_ms: 1000 + seq,
});

describe("AgentChatPane", () => {
  it("renders streaming prose, tool status, and inline errors", () => {
    const agent = makeAgent();
    const activity: StudioEvent[] = [
      ev(1, "agent.message", { turn_id: "t1", delta: "Checking ", done: false }),
      ev(2, "agent.tool_call", {
        turn_id: "t1",
        call_id: "c1",
        tool: "entity_get",
        status: "completed",
      }),
      ev(3, "agent.message", {
        turn_id: "t1",
        delta: "stats.",
        done: true,
        content: "Checking stats.",
      }),
      ev(4, "agent.error", { turn_id: "t2", code: "RATE_LIMIT", message: "Try again soon" }),
    ];
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={activity}
        proposals={[]}
      />,
    );

    expect(screen.getByText("Checking stats.")).toBeTruthy();
    expect(screen.getByText("entity_get")).toBeTruthy();
    expect(screen.getByText("completed")).toBeTruthy();
    expect(screen.getByText("Try again soon")).toBeTruthy();
  });

  it("says a new proposal is loading until the proposal list catches up", () => {
    render(
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={1}
        activity={[ev(1, "proposal.created", { proposal_id: "prop-1" })]}
        proposals={[]}
      />,
    );
    expect(screen.getByText("Proposal prop-1 · loading")).toBeTruthy();
  });

  it("renders inline proposal cards and rejects only the targeted proposal", async () => {
    const invoke = vi.fn<StudioClient["invokeCommand"]>(async () => ({}));
    const onReload = vi.fn();
    const agent = makeAgent();
    const p1 = makeProp("prop-1", "e1", 42);
    const p2 = makeProp("prop-2", "e2", 99);
    const activity: StudioEvent[] = [
      ev(1, "proposal.created", { proposal_id: "prop-1" }),
      ev(2, "proposal.created", { proposal_id: "prop-2" }),
    ];
    render(
      <AgentChatPane
        client={makeClient(agent, invoke)}
        projectId="proj-1"
        headRev={1}
        activity={activity}
        proposals={[p1, p2]}
        onCommitted={onReload}
      />,
    );

    const rejectButtons = screen.getAllByRole("button", { name: "Reject" });
    expect(rejectButtons).toHaveLength(2);
    const firstReject = rejectButtons[0];
    if (!firstReject) throw new Error("missing reject button");
    fireEvent.click(firstReject);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("changes_reject", {
        project_id: "proj-1",
        proposal_id: "prop-1",
        reason: "Rejected by user",
      }),
    );
    expect(invoke.mock.calls.filter(([n]) => n === "changes_reject")).toHaveLength(1);
    expect(onReload).toHaveBeenCalledWith(1);
  });

  it("shows Seat & Reload rN when emulator is behind headRev and triggers emu_reload_latest", async () => {
    const invoke = vi.fn(async () => ({}));
    const agent = makeAgent();
    render(
      <AgentChatPane
        client={makeClient(agent, invoke)}
        projectId="proj-1"
        headRev={3}
        loadedRev={1}
        activity={[ev(1, "revision.committed", { rev: 3 })]}
        proposals={[]}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Seat & Reload r3" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("emu_reload_latest", { project_id: "proj-1" }),
    );
  });

  it("pins a named checkpoint and rewinds to a pinned checkpoint", async () => {
    const invoke = vi.fn(async () => ({ rev: 4 }));
    const agent = makeAgent();
    const activity: StudioEvent[] = [
      ev(1, "revision.committed", { rev: 2 }),
      ev(2, "checkpoint.pinned", {
        id: "chk-1",
        project_id: "proj-1",
        rev: 1,
        label: "Baseline",
        kind: "manual",
        summary: "Initial",
        blob_sha256: "ab".repeat(32),
        created_at: 100,
      }),
    ];
    render(
      <AgentChatPane
        client={makeClient(agent, invoke)}
        projectId="proj-1"
        headRev={2}
        activity={activity}
        proposals={[]}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Pin checkpoint" }));
    fireEvent.change(screen.getByLabelText("Checkpoint label"), { target: { value: "Boss tune" } });
    fireEvent.click(screen.getByRole("button", { name: "Save pin" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("checkpoint_pin", {
        project_id: "proj-1",
        rev: 2,
        label: "Boss tune",
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Rewind to r1" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("checkpoint_rewind", {
        project_id: "proj-1",
        checkpoint_id: "chk-1",
      }),
    );
  });

  it("fetches entity record context and schema labels for inline entity proposal diffs", async () => {
    const invoke = vi.fn(async (name: string) => {
      if (name === "entity_get") {
        return {
          project_id: "proj-1",
          rev: 1,
          record: {
            schema_id: "stats",
            id: "e1",
            fields: { hp: { kind: "u16", value: 30 } },
          },
        };
      }
      return {};
    });
    const agent = makeAgent();
    render(
      <AgentChatPane
        client={makeClient(agent, invoke)}
        projectId="proj-1"
        headRev={1}
        schemas={[
          {
            id: "stats",
            label: "Stats",
            fields: [
              {
                name: "hp",
                label: "Hit Points",
                field_type: { kind: "u16" },
                constraints: { min: 0, max: 999, readonly: false },
              },
            ],
          },
        ]}
        activity={[ev(1, "proposal.created", { proposal_id: "prop-1" })]}
        proposals={[makeProp("prop-1", "e1", 42)]}
      />,
    );

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("entity_get", {
        project_id: "proj-1",
        schema_id: "stats",
        entity_id: "e1",
        rev: 1,
      }),
    );
    expect(await screen.findByText("30")).toBeTruthy();
    expect(screen.getByText("Hit Points")).toBeTruthy();
  });

  it("guards rewind through onBeforeRewind and hydrates saved checkpoints via checkpoint_list", async () => {
    const invoke = vi.fn<StudioClient["invokeCommand"]>(async (name) => {
      if (name === "checkpoint_list") {
        return {
          project_id: "proj-1",
          total: 1,
          offset: 0,
          limit: 50,
          truncated: false,
          next_offset: null,
          items: [
            {
              id: "chk-saved",
              project_id: "proj-1",
              rev: 1,
              label: "Saved pin",
              kind: "manual",
              summary: "",
              blob_sha256: "cd".repeat(32),
              created_at: 50,
            },
          ],
        };
      }
      return { rev: 4 };
    });
    const guard = vi.fn();
    render(
      <AgentChatPane
        client={makeClient(makeAgent(), invoke)}
        projectId="proj-1"
        headRev={3}
        activity={[]}
        proposals={[]}
        onBeforeRewind={guard}
      />,
    );

    expect(await screen.findByText("Saved pin")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Rewind to r1" }));
    expect(guard).toHaveBeenCalledTimes(1);
    expect(invoke.mock.calls.filter(([n]) => n === "checkpoint_rewind")).toHaveLength(0);

    const proceed = guard.mock.calls[0]?.[0] as (() => void) | undefined;
    proceed?.();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("checkpoint_rewind", {
        project_id: "proj-1",
        checkpoint_id: "chk-saved",
      }),
    );
  });

  it("loads persisted agent.status before opening Configure agent and retains pending proposals", async () => {
    const agent = makeAgent({
      status: vi.fn(async () => ({
        configured: true,
        provider: "open_ai_compatible" as const,
        model: "qwen2.5-coder",
        base_url: "http://127.0.0.1:11434/v1",
        has_key: false,
      })),
    });
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[makeProp("prop-evicted", "e1", 77)]}
      />,
    );

    expect(screen.getByRole("article", { name: "Proposal prop-evicted" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Configure agent" }));
    await waitFor(() => expect(agent.status).toHaveBeenCalledTimes(1));
    expect(((await screen.findByLabelText("Model")) as HTMLInputElement).value).toBe(
      "qwen2.5-coder",
    );
  });

  it("cancels a streaming agent turn when pressing Escape", async () => {
    const pending: { resolve?: () => void } = {};
    const agent = makeAgent({
      sendMessage: vi.fn(
        () =>
          new Promise<AgentTurnReply>((resolve) => {
            pending.resolve = () => resolve({ turn_id: "t1", content: "stopped", tool_calls: 0 });
          }),
      ),
    });
    const { container } = render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
      />,
    );

    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Balance starter" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect(await screen.findByRole("button", { name: /Stop/i })).toBeTruthy();
    fireEvent.keyDown(container.firstChild as Element, { key: "Escape" });

    await waitFor(() => expect(agent.cancelTurn).toHaveBeenCalledTimes(1));
    pending.resolve?.();
  });

  it("restores the submitted prompt when sending fails without overwriting newer drafts", async () => {
    const agent = makeAgent({
      sendMessage: vi.fn(async () => {
        throw { code: "NETWORK", message: "offline" };
      }),
    });
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
      />,
    );

    const input = screen.getByLabelText("Message") as HTMLTextAreaElement;
    fireEvent.change(input, { target: { value: "Keep this prompt" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(input.value).toBe("Keep this prompt");
  });

  it("shows the user's prompt and starts a new chat on request", async () => {
    const agent = makeAgent();
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[ev(1, "agent.prompt", { turn_id: "t1", text: "Raise HP" })]}
        proposals={[]}
      />,
    );
    expect(screen.getByText("Raise HP")).toBeTruthy();
    expect(screen.getByText("You")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "New chat" }));
    await waitFor(() => expect(agent.newChat).toHaveBeenCalledWith("proj-1"));
    expect(document.activeElement).toBe(screen.getByLabelText("Message"));
  });

  it("shows no error when the user stops a turn, and hands the prompt back", async () => {
    const agent = makeAgent({
      sendMessage: vi.fn(async () => {
        throw { code: "TURN_CANCELLED", message: "agent turn cancelled" };
      }),
    });
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[
          ev(1, "agent.prompt", { turn_id: "t1", text: "Go" }),
          ev(2, "agent.error", { turn_id: "t1", code: "TURN_CANCELLED", message: "cancelled" }),
        ]}
        proposals={[]}
      />,
    );
    const box = screen.getByLabelText("Message") as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "Go" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(box.value).toBe("");
    await waitFor(() => expect(box.value).toBe("Go"));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("Stopped")).toBeTruthy();
  });

  it("stops the turn and forgets the chat when its project closes", () => {
    const agent = makeAgent();
    const client = makeClient(agent);
    const pane = (id: string) => (
      <AgentChatPane client={client} projectId={id} headRev={1} activity={[]} proposals={[]} />
    );
    const { rerender, unmount } = render(pane("proj-1"));
    expect(agent.newChat).not.toHaveBeenCalled();
    rerender(pane("proj-2"));
    expect(agent.newChat).toHaveBeenLastCalledWith("proj-1");
    unmount();
    expect(agent.newChat).toHaveBeenLastCalledWith("proj-2");
  });

  it("moves focus to the message box on Send, so Esc reaches Stop", async () => {
    const agent = makeAgent({ sendMessage: vi.fn(() => new Promise<AgentTurnReply>(() => {})) });
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
      />,
    );
    const box = screen.getByLabelText("Message");
    fireEvent.change(box, { target: { value: "Go" } });
    const sendButton = screen.getByRole("button", { name: "Send" });
    sendButton.focus();
    fireEvent.click(sendButton);
    await screen.findByRole("button", { name: "Stop (Esc)" });
    expect(document.activeElement).toBe(box);
    fireEvent.keyDown(box, { key: "Escape" });
    expect(agent.cancelTurn).toHaveBeenCalled();
  });

  it("opens setup even when the saved settings cannot be read", async () => {
    const agent = makeAgent({
      status: vi.fn(async () => {
        throw { code: "KEYCHAIN_ERROR", message: "keychain denied" };
      }),
    });
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Configure agent" }));
    expect(await screen.findByRole("heading", { name: "Connect an agent" })).toBeTruthy();
  });

  it("follows tall output when previously near the bottom and preserves viewport after scrolling up", () => {
    const client = makeClient(makeAgent());
    const { container, rerender } = render(
      <AgentChatPane
        client={client}
        projectId="proj-1"
        headRev={1}
        activity={[ev(1, "agent.message", { turn_id: "t1", delta: "hi", done: true })]}
        proposals={[]}
      />,
    );
    const scroller = container.querySelector(".crt-chat-scroll") as HTMLDivElement;
    expect(scroller).toBeTruthy();

    let scrollHeight = 400;
    Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 300 });
    Object.defineProperty(scroller, "scrollHeight", {
      configurable: true,
      get: () => scrollHeight,
    });

    // User is near the bottom before a tall (+500px) update lands.
    scroller.scrollTop = 100;
    fireEvent.scroll(scroller);
    scrollHeight = 900;
    rerender(
      <AgentChatPane
        client={client}
        projectId="proj-1"
        headRev={1}
        activity={[
          ev(1, "agent.message", { turn_id: "t1", delta: "hi", done: true }),
          ev(2, "agent.message", { turn_id: "t2", delta: "tall reply", done: true }),
        ]}
        proposals={[]}
      />,
    );
    expect(scroller.scrollTop).toBe(900);

    // User scrolls well above the bottom threshold; next update must not yank scrollTop.
    scroller.scrollTop = 50;
    fireEvent.scroll(scroller);
    scrollHeight = 1400;
    rerender(
      <AgentChatPane
        client={client}
        projectId="proj-1"
        headRev={1}
        activity={[
          ev(1, "agent.message", { turn_id: "t1", delta: "hi", done: true }),
          ev(2, "agent.message", { turn_id: "t2", delta: "tall reply", done: true }),
          ev(3, "agent.message", { turn_id: "t3", delta: "another reply", done: true }),
        ]}
        proposals={[]}
      />,
    );
    expect(scroller.scrollTop).toBe(50);
  });
});
