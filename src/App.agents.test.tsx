// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import {
  type AgentAccess,
  type CliAgentAccess,
  type McpAccess,
  type StudioClient,
  createPreviewStudioClient,
} from "./ipc/client";
import type { AgentStatus, CliKind, CliState, StudioEvent } from "./ipc/types";
import { FAKE_PROJECT_ID, createFakeStudio } from "./testing/fakeStudio";

beforeEach(() => {
  window.innerWidth = 1440;
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const NOTHING_SAVED: AgentStatus = {
  configured: false,
  provider: null,
  model: null,
  base_url: null,
  has_key: false,
  cli: null,
};
const codexSaved: AgentStatus = {
  ...NOTHING_SAVED,
  configured: true,
  cli: "codex",
  model: "made-up-model",
};

const READY: CliState = { status: "ready", billing: "sign_in", signInEnds: null };
const SIGNED_OUT: CliState = { status: "signed_out" };
type States = Partial<Record<CliKind, CliState>>;

const mcp: McpAccess = {
  connection: async () => ({
    url: "http://127.0.0.1:4242/mcp",
    manifestPath: "/made-up/mcp-session.json",
    shimPath: "/made-up/mcp-stdio-shim",
  }),
  sessionToken: async () => "made-up-token",
  outsideAgents: async () => [{ id: "agy", installed: true, registration: "none" }],
  connectAgent: async (id) => ({ id, installed: true, registration: "current" }),
};

interface Setup {
  readonly saved?: AgentStatus;
  readonly states?: States;
  readonly project?: boolean;
}

/** A desktop app with made-up agent programs, each ready unless told. */
function agentApp({ saved = NOTHING_SAVED, states = {}, project = true }: Setup = {}) {
  const studio = createFakeStudio();
  let status = saved;
  let send: (event: StudioEvent) => void = () => {};
  let seq = 0;
  const emit = (kind: string, payload: unknown) =>
    act(() => {
      seq += 1;
      send({ seq, project_id: FAKE_PROJECT_ID, kind, payload, timestamp_ms: seq });
    });
  const cliAgents = {
    check: vi.fn<CliAgentAccess["check"]>(async (kind) => ({
      kind,
      state: states[kind] ?? READY,
      models: [],
    })),
    choose: vi.fn<CliAgentAccess["choose"]>(async (cli, model) => {
      status = { ...NOTHING_SAVED, configured: true, cli, model };
      return status;
    }),
    pickProgram: vi.fn<CliAgentAccess["pickProgram"]>(async () => null),
  };
  const agent = {
    ...(studio.client.agent as AgentAccess),
    status: vi.fn<AgentAccess["status"]>(async () => status),
    configure: vi.fn<AgentAccess["configure"]>(async ({ provider, model }) => {
      status = { ...NOTHING_SAVED, configured: true, provider, model };
      return status;
    }),
    sendMessage: vi.fn<AgentAccess["sendMessage"]>(async ({ prompt }) => {
      emit("agent.prompt", { turn_id: "one", text: prompt });
      emit("agent.message", { turn_id: "one", content: "Done.", done: true });
      return { turn_id: "one", content: "Done.", tool_calls: 0 };
    }),
  };
  const client: StudioClient = {
    ...studio.client,
    mode: "tauri",
    agent,
    cliAgents,
    mcp,
    subscribeStudioEvents: (onEvent, onError, onSubscribed) => {
      send = onEvent;
      return studio.client.subscribeStudioEvents(onEvent, onError, onSubscribed);
    },
  };
  render(<App client={client} {...(project && { initialProjectId: FAKE_PROJECT_ID })} />);
  return { agent, cliAgents, emit };
}

const button = (name: string) => screen.findByRole("button", { name });
const box = () => screen.getByLabelText<HTMLTextAreaElement>("Message");
async function say(text: string) {
  fireEvent.change(box(), { target: { value: text } });
  fireEvent.click(await button("Send"));
}
async function openSettings() {
  fireEvent.click(await button("Agent settings"));
  return screen.findByRole("dialog", { name: "Agent settings" });
}
/** Lets every answer that is already on its way arrive. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** Checks that answer when the test says so. */
function heldChecks(app: ReturnType<typeof agentApp>) {
  const held: (() => void)[] = [];
  app.cliAgents.check.mockImplementation(async (kind) => {
    await new Promise<void>((resolve) => held.push(resolve));
    return { kind, state: READY, models: [] };
  });
  return {
    held,
    answer: async () => {
      await act(async () => {
        for (const give of held) give();
      });
      await settle();
    },
  };
}

describe("first use", () => {
  it.each<[string, States, CliKind, string]>([
    ["both are ready", {}, "claude_code", "Claude Code"],
    ["Claude Code is signed out", { claude_code: SIGNED_OUT }, "codex", "Codex"],
  ])("picks the first ready agent when nothing is saved: %s", async (_, states, kind, name) => {
    const { cliAgents } = agentApp({ states });
    expect(await button(`Change agent or model: ${name}`)).toBeTruthy();
    expect(cliAgents.choose.mock.calls).toEqual([[kind, null]]);
  });

  it("chooses nothing when no agent is ready", async () => {
    const { cliAgents } = agentApp({ states: { claude_code: SIGNED_OUT, codex: SIGNED_OUT } });
    await button("Change agent or model: not set up");
    await settle();
    expect(cliAgents.choose).not.toHaveBeenCalled();
  });

  it("sends nothing until you send a message", async () => {
    const { agent } = agentApp();
    await button("Change agent or model: Claude Code");
    await settle();
    expect(agent.sendMessage).not.toHaveBeenCalled();
    await say("Who is the hardest enemy?");
    await waitFor(() => expect(agent.sendMessage).toHaveBeenCalledTimes(1));
  });

  it("asks no agent before a project is open", async () => {
    const { cliAgents } = agentApp({ project: false });
    await settle();
    expect(cliAgents.check).not.toHaveBeenCalled();
  });

  it("leaves a saved API setup alone and asks no agent", async () => {
    const saved: AgentStatus = {
      ...NOTHING_SAVED,
      configured: true,
      provider: "gemini",
      model: "made-up",
    };
    const { cliAgents } = agentApp({ saved });
    await button("Change agent or model: made-up");
    await settle();
    expect(cliAgents.check).not.toHaveBeenCalled();
    expect(cliAgents.choose).not.toHaveBeenCalled();
  });

  it("keeps what you set up while the agents were being checked", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held).toHaveLength(2));
    app.agent.status.mockResolvedValue(codexSaved);
    await checks.answer();
    expect(app.cliAgents.choose).not.toHaveBeenCalled();
    expect(await button("Change agent or model: Codex · made-up-model")).toBeTruthy();
  });

  it("chooses nothing when the settings can no longer be read", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held).toHaveLength(2));
    app.agent.status.mockRejectedValue({ code: "AGENT_SETTINGS", message: "made up" });
    await checks.answer();
    expect(app.cliAgents.choose).not.toHaveBeenCalled();
  });

  it("shares a check that is still out with Agent settings", async () => {
    const app = agentApp();
    app.cliAgents.check.mockImplementation(() => new Promise(() => {}));
    await waitFor(() => expect(app.cliAgents.check).toHaveBeenCalledTimes(2));
    await openSettings();
    await settle();
    expect(app.cliAgents.check).toHaveBeenCalledTimes(2);
  });
});

describe("the agent in use", () => {
  it("shows agent and model beside the message box and on the rail", async () => {
    agentApp({ saved: codexSaved });
    expect(await button("Change agent or model: Codex · made-up-model")).toBeTruthy();
    const rail = await button("Agent settings");
    expect(rail.getAttribute("aria-description")).toBe("Codex · made-up-model is set up");
  });
});

const openMenu = async () =>
  fireEvent.click(await screen.findByRole("button", { name: /^Change agent or model/ }));

/** A send that the agent fails after recording it. */
function failsWith(app: ReturnType<typeof agentApp>, code: string, message: string) {
  app.agent.sendMessage.mockImplementation(async ({ prompt }) => {
    app.emit("agent.prompt", { turn_id: "one", text: prompt });
    app.emit("agent.error", { turn_id: "one", code, message });
    throw { code, message };
  });
}

describe("in the chat", () => {
  it("switches agent beside the message box", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    await openMenu();
    fireEvent.click(
      await screen.findByRole("menuitemradio", { name: "Claude Code · Default model" }),
    );
    expect(await button("Change agent or model: Claude Code")).toBeTruthy();
    const rail = await button("Agent settings");
    expect(rail.getAttribute("aria-description")).toBe("Claude Code is set up");
  });

  it("says a switch starts a new chat only when there is one", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    await openMenu();
    const before = await screen.findByRole("menu");
    expect(before.textContent).not.toContain("Switching starts a new chat.");
    fireEvent.keyDown(before, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());

    await say("Who is the hardest enemy?");
    await screen.findByText("Done.");
    await openMenu();
    expect((await screen.findByRole("menu")).textContent).toContain("Switching starts a new chat.");
  });

  it("returns the message and offers the fix when the sign-in has ended", async () => {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    failsWith(app, "AGENT_SIGNED_OUT", "Your agent is signed out. Sign in again.");
    app.agent.sendMessage.mockImplementationOnce(async ({ prompt }) => {
      app.emit("agent.prompt", { turn_id: "one", text: prompt });
      // Typed while the reply was awaited, and kept.
      fireEvent.change(box(), { target: { value: "And the weakest?" } });
      app.emit("agent.error", { turn_id: "one", code: "AGENT_SIGNED_OUT", message: "made up" });
      throw { code: "AGENT_SIGNED_OUT", message: "made up" };
    });
    await say("Who is the hardest enemy?");

    const fix = (await screen.findByText("Sign in again.")).closest("[role='alert']");
    expect(fix?.textContent).toContain("Run codex login in a terminal, then send it again.");
    expect(box().value).toContain("Who is the hardest enemy?");
    expect(box().value).toContain("And the weakest?");
  });

  it.each([
    ["The agent stopped before it finished", "finished. Your next message starts a new"],
    ["This chat is too long. Your next message starts over.", "Your next message starts over."],
  ])("says the next message starts over after a stop: %s", async (message, said) => {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    failsWith(app, "AGENT_STOPPED", message);
    await say("Who is the hardest enemy?");
    const log = screen.getByRole("log", { name: "Conversation" });
    await waitFor(() => expect(log.textContent).toContain(said));
    expect(log.textContent?.match(/next message/g)).toHaveLength(1);
  });

  it("closes the menu on Escape without stopping the reply", async () => {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    app.agent.sendMessage.mockImplementation(() => new Promise(() => {}));
    const cancel = vi.spyOn(app.agent, "cancelTurn");
    await say("Who is the hardest enemy?");
    await openMenu();
    fireEvent.keyDown(await screen.findByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(cancel).not.toHaveBeenCalled();
  });
});

describe("Agent settings", () => {
  it("shows the agents, the terminal rows and the two folded parts, from the top", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    const dialog = await openSettings();
    const inside = within(dialog);
    expect(inside.getByRole("radiogroup", { name: "Chat in Cartridge with" })).toBeTruthy();
    expect(await inside.findByRole("button", { name: "Connect agy" })).toBeTruthy();
    expect(inside.getByRole("button", { name: "Use an API key or a local model" })).toBeTruthy();
    expect(inside.getByRole("button", { name: "Set up by hand" })).toBeTruthy();
    await waitFor(() => expect(document.activeElement).toBe(dialog));
  });

  it("still takes a local model or API key", async () => {
    const { agent } = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: "Use an API key or a local model" }));
    fireEvent.change(await dialog.findByRole("textbox", { name: "Model" }), {
      target: { value: "made-up-local" },
    });
    fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

    expect(await dialog.findByRole("button", { name: /· In use$/ })).toBeTruthy();
    expect(agent.configure).toHaveBeenCalledTimes(1);
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    expect(await button("Change agent or model: made-up-local")).toBeTruthy();
  });

  it("says a switch starts a new chat only when there is one", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    const before = await openSettings();
    expect(before.textContent).not.toContain("Switching starts a new chat.");
    fireEvent.keyDown(before, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    await say("Who is the hardest enemy?");
    await screen.findByText("Done.");
    expect((await openSettings()).textContent).toContain("Switching starts a new chat.");
  });

  it("keeps Cmd+K from opening the palette behind it", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    await openSettings();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Find a record"]')).toBeNull();
  });

  it("is absent in the browser preview, which has no server", () => {
    render(<App client={createPreviewStudioClient()} />);
    expect(screen.queryByRole("button", { name: "Agent settings…" })).toBeNull();
  });
});
