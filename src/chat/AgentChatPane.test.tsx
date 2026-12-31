// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { APPROVED_WITH_EDITS } from "../approvals/versionActions";
import type { AgentAccess, StudioClient } from "../ipc/client";
import type { AgentStatus, AgentTurnReply, ProposalSummary, StudioEvent } from "../ipc/types";
import { createMapStore } from "../map/mapStore";
import { AgentChatPane } from "./AgentChatPane";
import { createDraftStore } from "./draft";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function makeAgent(overrides: Partial<AgentAccess> = {}): AgentAccess {
  return {
    configure: vi.fn(async (input) => ({
      configured: true,
      provider: input.provider,
      model: input.model,
      base_url: input.base_url ?? null,
      has_key: true,
      cli: null,
      effort: null,
    })),
    status: vi.fn(async () => ({
      configured: true,
      provider: "anthropic" as const,
      model: "claude-sonnet-4",
      base_url: null,
      has_key: true,
      cli: null,
      effort: null,
    })),
    testConnection: vi.fn(async () => ({
      ok: true,
      provider: "anthropic" as const,
      model: "claude-sonnet-4",
    })),
    sendMessage: vi.fn(async () => ({ turn_id: "turn-1", content: "Done", tool_calls: 0 })),
    cancelTurn: vi.fn(async () => true),
    newChat: vi.fn(async () => {}),
    findLocalModels: vi.fn(async () => []),
    listModels: vi.fn(async () => ({ models: [], partial: false })),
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

const SET_UP: AgentStatus = {
  configured: true,
  provider: "anthropic",
  model: "claude-sonnet-4",
  base_url: null,
  has_key: true,
  cli: null,
  effort: null,
};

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
  it("renders streaming prose, one quiet tool line that opens, and inline errors", () => {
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
    expect(screen.queryByText(/entity_get/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^Read/ }));
    expect(screen.getByText(/entity_get · completed/)).toBeTruthy();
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
    expect(screen.getByText("Loading a suggestion…")).toBeTruthy();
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

  /** A chat of six rows that scrolls, 300 px high and as wide as you say. */
  function openScroller() {
    const told = new Set<() => void>();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(readonly tell: () => void) {
          told.add(tell);
        }
        observe() {}
        unobserve() {}
        disconnect() {
          told.delete(this.tell);
        }
      },
    );
    const at = { width: 800, height: 300, top: 0, grown: 0, inside: false };
    /** Each row holds 160,000 px of words, so half as wide it is twice as high. */
    const high = () => 160000 / at.width;
    const all = () => 6 * high() + at.grown;
    const stub = (name: "clientWidth" | "clientHeight" | "scrollHeight", get: () => number) =>
      vi.spyOn(Element.prototype, name, "get").mockImplementation(get);
    stub("clientWidth", () => at.width);
    stub("clientHeight", () => at.height);
    stub("scrollHeight", all);
    vi.spyOn(Element.prototype, "scrollTop", "get").mockImplementation(() => at.top);
    vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation((to) => {
      at.top = Math.max(0, Math.min(all() - at.height, to));
    });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (
      this: Element,
    ) {
      const rows = [...document.querySelectorAll(".crt-chat-feed > *")];
      const row = rows.findIndex((each) => each.contains(this));
      if (row < 0) return new DOMRect(0, 0, 0, at.height);
      // What is in a row is as high as the row was before it grew, unless that grew too.
      const grown = row === 5 && (at.inside || rows[row] === this) ? at.grown : 0;
      return new DOMRect(0, row * high() - at.top, at.width, high() + grown);
    });
    const activity = [1, 2, 3, 4, 5, 6].map((seq) =>
      ev(seq, "revision.committed", { rev: seq, summary: `Change ${seq}` }),
    );
    render(
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={6}
        activity={activity}
        proposals={[]}
      />,
    );
    const scroller = document.querySelector(".crt-chat-scroll") as HTMLElement;
    const resize = (to: Partial<typeof at>) => {
      Object.assign(at, to);
      // The browser scrolls when the end comes closer than the position was.
      fireEvent.scroll(scroller);
      act(() => {
        for (const tell of told) tell();
      });
      fireEvent.scroll(scroller);
    };
    const scroll = (to: number) => {
      scroller.scrollTop = to;
      fireEvent.scroll(scroller);
    };
    resize({});
    return { at, resize, scroll };
  }

  it("keeps what you were reading at the top as the chat gets narrower, and back", () => {
    const { at, resize, scroll } = openScroller();
    expect(at.top).toBe(900);
    // A quarter into the third one.
    scroll(450);
    resize({ width: 400 });
    expect(at.top).toBe(900);
    resize({ width: 560 });
    resize({ width: 800 });
    expect(at.top).toBeCloseTo(450);
    // At the end it stays at the end.
    scroll(900);
    resize({ width: 400 });
    expect(at.top).toBe(2100);
  });

  it("keeps your place in an answer that grows, also as the message box does", () => {
    const { at, resize, scroll } = openScroller();
    resize({ grown: 1000 });
    scroll(1100);
    resize({ grown: 3000 });
    expect(at.top).toBe(1100);
    resize({ height: 270 });
    expect(at.top).toBe(1100);
    // Both at once, as when an answer comes in while the map fills the window.
    resize({ grown: 5000, height: 240 });
    expect(at.top).toBe(1100);
  });

  it("keeps your place in a card that grows once it has loaded", () => {
    const { at, resize, scroll } = openScroller();
    resize({ grown: 500, inside: true });
    scroll(1100);
    resize({ grown: 2000 });
    resize({ height: 270 });
    expect(at.top).toBeCloseTo(1100);
  });

  it("shows what you send from further up, though the message box gets smaller", async () => {
    const { at, resize, scroll } = openScroller();
    resize({ height: 200 });
    scroll(450);
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "One\nTwo\nThree" } });
    expect(screen.getByRole("button", { name: "Go to latest" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    resize({ height: 300, grown: 400 });
    expect(at.top).toBe(1300);
    expect(screen.queryByRole("button", { name: "Go to latest" })).toBeNull();
    await act(async () => {});
  });

  it("offers to load the version while the emulator is behind, and loads through its owner", async () => {
    const onLoadLatest = vi.fn(async () => {});
    const client = makeClient(makeAgent());
    const pane = (loadedRev: number) => (
      <AgentChatPane
        client={client}
        projectId="proj-1"
        headRev={3}
        loadedRev={loadedRev}
        activity={[ev(1, "revision.committed", { rev: 3 })]}
        proposals={[]}
        onLoadLatest={onLoadLatest}
      />
    );
    const { rerender } = render(pane(1));
    fireEvent.click(screen.getByRole("button", { name: "Load this version" }));
    await waitFor(() => expect(onLoadLatest).toHaveBeenCalledTimes(1));
    rerender(pane(3));
    expect(screen.queryByRole("button", { name: "Load this version" })).toBeNull();
  });

  it("saves a named checkpoint and restores it", async () => {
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

    fireEvent.click(screen.getByRole("button", { name: "Save checkpoint" }));
    fireEvent.change(screen.getByLabelText("Checkpoint name"), { target: { value: "Boss tune" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("checkpoint_pin", {
        project_id: "proj-1",
        rev: 2,
        label: "Boss tune",
      }),
    );

    fireEvent.click(await screen.findByRole("button", { name: "Restore Baseline" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("checkpoint_rewind", {
        project_id: "proj-1",
        checkpoint_id: "chk-1",
      }),
    );
  });

  it("shows a suggestion before and after, with its values named", async () => {
    const invoke = vi.fn(async (name: string) => {
      if (name === "change_preview") {
        const view = (hp: number) => ({
          record: { schema_id: "stats", id: "e1", fields: { hp: { kind: "u16", value: hp } } },
          outcome: null,
        });
        const record = { schema_id: "stats", entity_id: "e1", before: view(30), after: view(42) };
        return { project_id: "proj-1", rev: 1, records: [{ ...record, notes: [], error: null }] };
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
      expect(invoke).toHaveBeenCalledWith("change_preview", {
        project_id: "proj-1",
        rev: 1,
        edits: [
          { schema_id: "stats", entity_id: "e1", fields: { hp: { kind: "u16", value: 42 } } },
        ],
      }),
    );
    expect(await screen.findByRole("button", { name: "Put hit points back to 30" })).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Hit Points" }).value).toBe("42");
  });

  it("guards a restore through onBeforeCommit and hydrates saved checkpoints via checkpoint_list", async () => {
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
              label: "Saved checkpoint",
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
        onBeforeCommit={guard}
      />,
    );

    const name = await screen.findByText("Saved checkpoint");
    expect(name.tagName).toBe("BDI");
    expect(name.parentElement?.textContent).toBe("Saved checkpoint · v1");
    fireEvent.click(screen.getByRole("button", { name: "Restore Saved checkpoint" }));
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

  it("keeps a pending suggestion whose event has aged out, and names the model in use", () => {
    const onSetUpAgent = vi.fn();
    render(
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[makeProp("prop-evicted", "e1", 77)]}
        agentStatus={{
          configured: true,
          provider: "open_ai_compatible",
          model: "qwen2.5-coder",
          base_url: null,
          has_key: false,
          cli: null,
          effort: null,
        }}
        onSetUpAgent={onSetUpAgent}
      />,
    );
    expect(screen.getByRole("article", { name: "Suggestion for stats e1" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Agent settings: qwen2.5-coder" }));
    expect(onSetUpAgent).toHaveBeenCalledTimes(1);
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

  it("restores sent text cleanly via joinDrafts when sending fails with an empty box", async () => {
    const fail = { reject: (_err: unknown) => {} };
    const agent = makeAgent({
      sendMessage: vi.fn(
        () =>
          new Promise<AgentTurnReply>((_resolve, reject) => {
            fail.reject = reject;
          }),
      ),
    });
    const client = makeClient(agent);
    const pane = (activity: readonly StudioEvent[]) => (
      <AgentChatPane
        client={client}
        projectId="proj-1"
        headRev={1}
        activity={activity}
        proposals={[]}
      />
    );
    const { rerender } = render(pane([]));
    const input = screen.getByLabelText("Message") as HTMLTextAreaElement;
    fireEvent.change(input, { target: { value: "Keep this prompt" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(input.value).toBe("");
    // Even after the prompt event was recorded, an empty box gets the sent text back cleanly.
    rerender(pane([ev(1, "agent.prompt", { turn_id: "t1", text: "Keep this prompt" })]));
    await act(async () => {
      fail.reject({ code: "NETWORK", message: "offline" });
    });
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(input.value).toBe("Keep this prompt");
  });

  it("offers starters in an empty chat, and puts the chosen one in the message box", () => {
    const agent = makeAgent();
    render(
      <AgentChatPane
        client={makeClient(agent)}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
        agentStatus={SET_UP}
      />,
    );
    for (const name of ["Explore changes", "Show records", "Suggest a change"])
      expect(screen.getByRole("button", { name })).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Explore changes" }));

    const box = screen.getByLabelText<HTMLTextAreaElement>("Message");
    expect(box.value).toBe("What can I change in this game?");
    expect(document.activeElement).toBe(box);
    expect(agent.sendMessage).not.toHaveBeenCalled();
    // A second press would replace what's in the box.
    expect(screen.queryByRole("button", { name: "Explore changes" })).toBeNull();
  });

  it("offers setup instead of starters until an agent is set up", () => {
    render(
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
        agentStatus={{ ...SET_UP, configured: false }}
        onSetUpAgent={() => {}}
      />,
    );
    expect(screen.getAllByRole("button", { name: "Set up an agent" }).length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: "Explore changes" })).toBeNull();
  });

  it("dismisses an error and returns to the message box", async () => {
    const agent = makeAgent({
      sendMessage: vi.fn().mockRejectedValue({ code: "RATE_LIMIT", message: "Try again soon" }),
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
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Raise HP" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    fireEvent.click(await screen.findByRole("button", { name: "Dismiss" }));

    expect(screen.queryByText("Try again soon")).toBeNull();
    expect(document.activeElement).toBe(screen.getByLabelText("Message"));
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

  it("says a suggestion was approved with edits, and keeps the card of a saved one", async () => {
    render(
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={2}
        loadedRev={2}
        schemas={[]}
        activity={[
          ev(1, "proposal.created", { proposal_id: "prop-1" }),
          ev(2, "proposal.created", { proposal_id: "prop-2" }),
        ]}
        proposals={[
          {
            ...makeProp("prop-1", "e1", 9),
            status: "rejected",
            reject_reason: APPROVED_WITH_EDITS,
          },
          { ...makeProp("prop-2", "e1", 12), status: "committed" },
        ]}
        onCommitted={() => {}}
      />,
    );
    expect(await screen.findByText(/approved with your edits/)).toBeTruthy();
    expect(screen.getByRole("article", { name: /stats e1/ }).textContent).toContain("Approved");
  });

  it("folds a replaced suggestion to one line and keeps the newer one's card", async () => {
    const old = makeProp("prop-1", "e1", 9);
    render(
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={1}
        activity={[
          ev(1, "proposal.created", { proposal_id: "prop-1" }),
          ev(2, "proposal.created", { proposal_id: "prop-2" }),
        ]}
        proposals={[
          { ...old, status: "rejected", reject_reason: "replaced_by:prop-2" },
          makeProp("prop-2", "e1", 12),
        ]}
      />,
    );
    expect(await screen.findByText("Replaced by a newer suggestion")).toBeTruthy();
    expect(screen.getAllByRole("article")).toHaveLength(1);
  });

  const RECORD = makeProp("prop-1", "e1", 42);
  const BYTES: ProposalSummary = {
    ...RECORD,
    patch_json: JSON.stringify({
      kind: "byte_patches",
      patches: [{ offset: 16, bytes: [5] }],
      what_changes: "You start with 5 lives.",
      parts: [{ name: "Lives", number: true, can_be_negative: false }],
    }),
  };
  it("calls a person's own save saved, and says when one wasn't", async () => {
    const own = { ...RECORD, request_id: "edit-1766480000000-1" };
    const pane = (proposal: ProposalSummary) => (
      <AgentChatPane
        client={makeClient(makeAgent())}
        projectId="proj-1"
        headRev={2}
        activity={[ev(1, "proposal.created", { proposal_id: "prop-1" })]}
        proposals={[proposal]}
      />
    );
    const { rerender } = render(pane({ ...own, status: "committed" }));
    const card = await screen.findByRole("article", { name: "Your change to stats e1" });
    expect(within(card).getByText("Saved")).toBeTruthy();
    expect(card.textContent).not.toMatch(/Approved|Suggest/);

    rerender(pane({ ...own, status: "rejected", reject_reason: "Could not be saved" }));
    await waitFor(() =>
      expect(document.querySelector("p.crt-chat-aside")?.textContent).toBe(
        "Not saved: your change to stats e1",
      ),
    );
  });

  it.each([
    ["a record", RECORD, "Approve", "committed", "Suggestion for stats e1"],
    ["a record", RECORD, "Reject", "rejected", "Suggestion for stats e1 rejected"],
    ["bytes", BYTES, "Approve", "committed", "Suggestion: You start with 5 lives."],
    ["bytes", BYTES, "Reject", "rejected", "Suggestion rejected: You start with 5 lives."],
  ] as const)(
    "keeps a suggestion for %s that was waiting when the project opened: %#",
    async (_, waiting, press, status, words) => {
      const invoke = vi.fn(async () => ({ rev: 2 }));
      const client = makeClient(makeAgent(), invoke);
      const pane = (activity: readonly StudioEvent[], proposal: ProposalSummary, headRev = 1) => (
        <AgentChatPane
          client={client}
          projectId="proj-1"
          headRev={headRev}
          activity={activity}
          proposals={[proposal]}
        />
      );
      const rows = () =>
        [...document.querySelectorAll<HTMLElement>(".crt-chat-row")].map((r) => r.dataset.kind);
      const prompt = ev(1, "agent.prompt", { turn_id: "t1", text: "Hi" });
      const { rerender } = render(pane([], waiting));
      rerender(pane([prompt], waiting));
      const button = screen.getByRole<HTMLButtonElement>("button", { name: press });
      await waitFor(() => expect(button.disabled).toBe(false));
      fireEvent.click(button);
      const command = press === "Approve" ? "changes_commit" : "changes_reject";
      await waitFor(() =>
        expect(invoke).toHaveBeenCalledWith(
          command,
          expect.objectContaining({ proposal_id: "prop-1" }),
        ),
      );

      const closed = { ...waiting, status } as ProposalSummary;
      const headRev = press === "Approve" ? 2 : 1;
      rerender(pane([prompt], closed, headRev));
      const shown = () =>
        status === "committed"
          ? screen.getByRole("article", { name: words }).textContent
          : document.querySelector("p.crt-chat-aside")?.textContent;
      await waitFor(() => expect(shown()).toContain(status === "committed" ? "Approved" : words));
      expect(rows()).toEqual(["proposal", "prompt"]);
      // Its own event can still arrive.
      const late = ev(2, "proposal.created", { proposal_id: "prop-1" });
      rerender(pane([prompt, late], closed, headRev));
      expect(rows()).toEqual(["proposal", "prompt"]);
    },
  );

  it("wires ReviewCard loadedRev while preserving ChatLinks, MapStore, DraftStore, EditGuard, and Rust commit", async () => {
    const invoke = vi.fn<StudioClient["invokeCommand"]>(async () => ({ rev: 3 }));
    const links = {
      openEntity: vi.fn(),
      openBytes: vi.fn(),
      openChanges: vi.fn(),
    };
    const draftStore = createDraftStore();
    const mapStore = createMapStore();
    const onBeforeCommit = vi.fn((run: () => void) => run());
    const proposal: ProposalSummary = { ...makeProp("prop-1", "e1", 42), expected_revision: 2 };
    render(
      <AgentChatPane
        client={makeClient(makeAgent(), invoke)}
        projectId="proj-1"
        headRev={2}
        loadedRev={1}
        romSize={256}
        activity={[ev(1, "proposal.created", { proposal_id: "prop-1" })]}
        proposals={[proposal]}
        links={links}
        message={draftStore}
        map={mapStore}
        onBeforeCommit={onBeforeCommit}
      />,
    );

    const review = document.querySelector<HTMLElement>(".kb-chat-review");
    expect(review?.dataset.drift).toBe("current");
    expect(review?.dataset.freshness).toBe("stale");
    expect(review?.textContent).toContain("Stale, passed on 1");

    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Check stats" } });
    expect(draftStore.get().text).toBe("Check stats");

    fireEvent.click(screen.getByRole("button", { name: "View bytes" }));
    expect(links.openBytes).toHaveBeenCalledWith(16);

    const approve = screen.getByRole<HTMLButtonElement>("button", { name: "Approve" });
    await waitFor(() => expect(approve.disabled).toBe(false));
    fireEvent.click(approve);
    expect(onBeforeCommit).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-1",
      }),
    );
  });
});
