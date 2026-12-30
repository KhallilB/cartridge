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
import type { AgentStatus, CliKind, CliState, ProjectSnapshot, StudioEvent } from "./ipc/types";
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
  effort: null,
};
const codexSaved: AgentStatus = {
  ...NOTHING_SAVED,
  configured: true,
  cli: "codex",
  effort: null,
  model: "made-up-model",
};

const READY: CliState = { status: "ready", billing: "sign_in", signInEnds: null };
const SIGNED_OUT: CliState = { status: "signed_out" };
const API_KEY: CliState = { ...READY, billing: "api_key" };
const OTHER_SERVICE: CliState = { ...READY, billing: "other" };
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
  readonly planUsage?: CliAgentAccess["planUsage"];
}

/** A desktop app with made-up agent programs, each ready unless told. */
function agentApp({ saved = NOTHING_SAVED, states = {}, project = true, planUsage }: Setup = {}) {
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
    choose: vi.fn<CliAgentAccess["choose"]>(async (cli, model, effort) => {
      status = { ...NOTHING_SAVED, configured: true, cli, model, effort };
      return status;
    }),
    // As the host does: only over nothing, and always with the agent's default model.
    chooseFirst: vi.fn<CliAgentAccess["chooseFirst"]>(async (cli) => {
      if (!status.configured) status = { ...NOTHING_SAVED, configured: true, cli };
      return status;
    }),
    pickProgram: vi.fn<CliAgentAccess["pickProgram"]>(async () => null),
    planUsage,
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
  const invoke = vi.fn(withLibrary(studio.client.invokeCommand));
  const client: StudioClient = {
    ...studio.client,
    mode: "tauri",
    invokeCommand: invoke,
    agent,
    cliAgents,
    mcp,
    subscribeStudioEvents: (onEvent, onError, onSubscribed) => {
      send = onEvent;
      return studio.client.subscribeStudioEvents(onEvent, onError, onSubscribed);
    },
  };
  render(<App client={client} {...(project && { initialProjectId: FAKE_PROJECT_ID })} />);
  /** Saves a setup behind the window's back. */
  const save = (next: AgentStatus) => {
    status = next;
  };
  return { agent, cliAgents, emit, invoke, save };
}

const button = (name: string) => screen.findByRole("button", { name });
const setUps = () => screen.queryAllByRole("button", { name: "Set up an agent" });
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
  const held = new Map<CliKind, (state: CliState) => void>();
  app.cliAgents.check.mockImplementation(
    (kind) =>
      new Promise((resolve) => held.set(kind, (state) => resolve({ kind, state, models: [] }))),
  );
  const answer = async (states: States = { claude_code: READY, codex: READY }) => {
    await act(async () => {
      for (const [kind, state] of Object.entries(states)) held.get(kind as CliKind)?.(state);
    });
    await settle();
  };
  return { held, answer };
}

/** Gives the app a library in which the open project can be deleted. */
function withLibrary(invoke: StudioClient["invokeCommand"]): StudioClient["invokeCommand"] {
  return async (name, params) => {
    if (name === "project_delete") {
      return { deleted_project_id: FAKE_PROJECT_ID, base_blob_sha256: "made-up" };
    }
    if (name === "rom_library_list") return { items: [], next_offset: null };
    if (name !== "project_list") return invoke(name, params);
    const { project, header } = (await invoke("project_get", {})) as ProjectSnapshot;
    const layer = { layer: 1, profile_id: null, profile_title: null, downgrade_reason: null };
    return { items: [{ ...project, created_at: 1, header, ...layer }], next_offset: null };
  };
}

describe("first use", () => {
  it.each<[string, States, CliKind, string]>([
    ["both are ready", {}, "claude_code", "Claude Code"],
    ["Claude Code is signed out", { claude_code: SIGNED_OUT }, "codex", "Codex"],
    ["Claude Code bills an API key", { claude_code: API_KEY }, "codex", "Codex"],
    ["Claude Code uses another service", { claude_code: OTHER_SERVICE }, "codex", "Codex"],
  ])("picks the first ready agent when nothing is saved: %s", async (_, states, kind, name) => {
    const { cliAgents } = agentApp({ states });
    expect(await button(`Change agent or model: ${name}`)).toBeTruthy();
    expect(cliAgents.chooseFirst.mock.calls).toEqual([[kind]]);
  });

  it.each<[string, States]>([
    ["no agent is ready", { claude_code: SIGNED_OUT, codex: SIGNED_OUT }],
    ["neither is signed in to pay", { claude_code: API_KEY, codex: OTHER_SERVICE }],
  ])("chooses nothing when %s", async (_, states) => {
    const { cliAgents } = agentApp({ states });
    // The empty chat's button, and the one beside the message box.
    await waitFor(() => expect(setUps()).toHaveLength(2));
    await settle();
    expect(cliAgents.chooseFirst).not.toHaveBeenCalled();
  });

  it("asks the agent it picks only once, until the menu is opened", async () => {
    const { cliAgents } = agentApp();
    const models = [
      {
        id: "made-large",
        name: "Made-up Large",
        isDefault: true,
        efforts: [],
        defaultEffort: null,
      },
    ];
    cliAgents.check.mockImplementation(async (kind) => ({ kind, state: READY, models }));
    const used = await button("Change agent or model: Claude Code · Made-up Large");
    await settle();
    expect(cliAgents.check.mock.calls).toEqual([["claude_code"], ["codex"]]);

    fireEvent.click(used);
    await settle();
    expect(cliAgents.check).toHaveBeenCalledTimes(4);
  });

  it("forgets the answer it kept once you have picked by hand", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held.size).toBe(2));
    // Codex has answered and Claude Code hasn't, so first use is still waiting.
    await checks.answer({ codex: READY });
    const dialog = within(await openSettings());
    await checks.answer({ codex: READY });
    fireEvent.click(await dialog.findByRole("radio", { name: "Codex" }));
    await settle();
    await checks.answer({ codex: READY });
    await checks.answer({ claude_code: SIGNED_OUT });
    expect(app.cliAgents.chooseFirst.mock.calls).toEqual([["codex"]]);
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    app.cliAgents.check.mockImplementation(async (kind) => ({
      kind,
      state: SIGNED_OUT,
      models: [],
    }));
    const again = within(await openSettings());
    await settle();
    expect(again.getByRole("group", { name: "Codex" }).textContent).toContain("Sign in again");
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
    expect(cliAgents.chooseFirst).not.toHaveBeenCalled();
  });

  it("keeps what you set up while the agents were being checked", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held.size).toBe(2));
    app.save(codexSaved);
    await checks.answer();
    expect(await button("Change agent or model: Codex · made-up-model")).toBeTruthy();
    expect(app.cliAgents.choose).not.toHaveBeenCalled();
  });

  it("saves nothing when the project is closed while the agents are checked", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held.size).toBe(2));
    fireEvent.click(await button("Project menu"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    const library = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(await within(library).findByRole("button", { name: /^Delete / }));
    fireEvent.click(await button("Delete project"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await checks.answer();
    expect(app.cliAgents.chooseFirst).not.toHaveBeenCalled();
  });

  it("picks Codex when Claude Code's check fails", async () => {
    const { cliAgents } = agentApp();
    cliAgents.check.mockImplementation(async (kind) => {
      if (kind === "claude_code") throw { code: "INTERNAL", message: "made up" };
      return { kind, state: READY, models: [] };
    });
    expect(await button("Change agent or model: Codex")).toBeTruthy();
  });

  it("offers the setup when the pick can't be saved", async () => {
    const app = agentApp();
    app.cliAgents.chooseFirst.mockRejectedValue({ code: "AGENT_SETTINGS", message: "made up" });
    await waitFor(() => expect(setUps()).toHaveLength(2));
    expect(app.cliAgents.chooseFirst).toHaveBeenCalledTimes(1);
  });

  const setUp = () => screen.queryByRole("button", { name: /set up/i });
  const send = () => screen.getByRole<HTMLButtonElement>("button", { name: "Send" });

  it("holds Send and offers no setup while the agents are checked", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    expect(await screen.findByText("Checking your agents…")).toBeTruthy();
    expect(setUp()).toBeNull();
    fireEvent.change(box(), { target: { value: "Who is the hardest enemy?" } });
    fireEvent.keyDown(box(), { key: "Enter" });
    await settle();
    expect(send().disabled).toBe(true);
    expect(app.agent.sendMessage).not.toHaveBeenCalled();

    await checks.answer();
    expect(screen.queryByText("Checking your agents…")).toBeNull();
    expect(box().value).toBe("Who is the hardest enemy?");
    expect(send().disabled).toBe(false);
  });

  it("shows the setup only once every check has ended without a pick", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await screen.findByText("Checking your agents…");
    await checks.answer({ claude_code: SIGNED_OUT });
    expect(setUp()).toBeNull();
    await checks.answer({ codex: SIGNED_OUT });
    expect(setUps()).toHaveLength(2);
    expect(screen.queryByText("Checking your agents…")).toBeNull();
  });

  it("waits for Claude Code, and not for an agent after it", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held.size).toBe(2));
    await checks.answer({ codex: READY });
    expect(app.cliAgents.chooseFirst).not.toHaveBeenCalled();
    await checks.answer({ claude_code: READY });
    expect(await button("Change agent or model: Claude Code")).toBeTruthy();
    cleanup();

    const other = agentApp();
    const later = heldChecks(other);
    await waitFor(() => expect(later.held.size).toBe(2));
    await later.answer({ claude_code: READY });
    expect(await button("Change agent or model: Claude Code")).toBeTruthy();
    expect(screen.queryByText("Checking your agents…")).toBeNull();
  });

  it("stops saying it is checking once the project is closed", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held.size).toBe(2));
    fireEvent.click(await button("Project menu"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    const library = await screen.findByRole("dialog", { name: "Project library" });
    fireEvent.click(await within(library).findByRole("button", { name: /^Delete / }));
    fireEvent.click(await button("Delete project"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const rail = await button("Agent settings");
    expect(rail.getAttribute("aria-description")).not.toBe("Checking the agent");
  });

  it("says on the rail that it is checking, while it is", async () => {
    const app = agentApp();
    const checks = heldChecks(app);
    await screen.findByText("Checking your agents…");
    const rail = await button("Agent settings");
    expect(rail.getAttribute("aria-description")).toBe("Checking the agent");
    await checks.answer();
    expect(rail.getAttribute("aria-description")).toBe("Claude Code is set up");
  });

  it("stops waiting once an agent is set up by hand", async () => {
    const app = agentApp();
    heldChecks(app);
    await screen.findByText("Checking your agents…");
    fireEvent.change(box(), { target: { value: "Who is the hardest enemy?" } });
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: /API key or a local model/ }));
    const field = await dialog.findByRole("combobox", { name: "Model" });
    fireEvent.change(field, { target: { value: "made-up-local" } });
    fireEvent.click(dialog.getByRole("button", { name: "Connect" }));
    await settle();
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByText("Checking your agents…")).toBeNull();
    expect(send().disabled).toBe(false);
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

const picker = () => screen.findByRole("dialog", { name: "Agent, model and effort" });
const pickClaude = async () => {
  await openMenu();
  fireEvent.click(await screen.findByRole("radio", { name: "Claude Code" }));
  return screen.findByRole("option", { name: "Default model" });
};
const closePicker = async () => {
  fireEvent.keyDown(await picker(), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
};

/** A send that the agent fails after recording it. */
function failsWith(
  app: ReturnType<typeof agentApp>,
  code: string,
  message: string,
  chatEnded = true,
) {
  app.agent.sendMessage.mockImplementation(async ({ prompt }) => {
    app.emit("agent.prompt", { turn_id: "one", text: prompt });
    app.emit("agent.error", { turn_id: "one", code, message, chat_ended: chatEnded });
    throw { code, message };
  });
}

describe("in the chat", () => {
  it("switches agent beside the message box", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    fireEvent.click(await pickClaude());
    expect(await button("Change agent or model: Claude Code")).toBeTruthy();
    const rail = await button("Agent settings");
    expect(rail.getAttribute("aria-description")).toBe("Claude Code is set up");
  });

  it("says a switch starts a new chat only when there is one", async () => {
    agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    await openMenu();
    expect((await picker()).textContent).not.toContain("starts a new chat.");
    await closePicker();

    await say("Who is the hardest enemy?");
    await screen.findByText("Done.");
    await openMenu();
    expect((await picker()).textContent).toContain("Changing any of these starts a new chat.");
  });

  const claudeSaved: AgentStatus = { ...NOTHING_SAVED, configured: true, cli: "claude_code" };
  const notices = () => screen.queryAllByText("Sign in again.");

  it("says before the first message that the saved agent is signed out", async () => {
    const { cliAgents } = agentApp({ saved: claudeSaved, states: { claude_code: SIGNED_OUT } });
    const notice = (await screen.findByText("Sign in again.")).closest("[role='alert']");
    expect(notice?.textContent).toContain("Run claude auth login in a terminal.");
    expect(cliAgents.check.mock.calls).toEqual([["claude_code"]]);

    cliAgents.check.mockImplementation(async (kind) => ({ kind, state: READY, models: [] }));
    await openMenu();
    await waitFor(() => expect(notices()).toHaveLength(0));
  });

  it("drops the early notice once a message is sent, and never shows two", async () => {
    const app = agentApp({ saved: claudeSaved, states: { claude_code: SIGNED_OUT } });
    await screen.findByText("Sign in again.");
    await say("Who is the hardest enemy?");
    await screen.findByText("Done.");
    expect(notices()).toHaveLength(0);

    failsWith(app, "AGENT_SIGNED_OUT", "Your agent is signed out. Sign in again.");
    await say("And the weakest?");
    await waitFor(() => expect(notices()).toHaveLength(1));
    await openMenu();
    await settle();
    expect(notices()).toHaveLength(1);
  });

  /** Signs the agents in behind the window's back, and has Agent settings look. */
  async function signInAndOpenSettings(app: ReturnType<typeof agentApp>) {
    app.cliAgents.check.mockImplementation(async (kind) => ({ kind, state: READY, models: [] }));
    const dialog = await openSettings();
    await settle();
    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  }

  it("drops the early notice once Agent settings finds the agent ready", async () => {
    const app = agentApp({ saved: claudeSaved, states: { claude_code: SIGNED_OUT } });
    await screen.findByText("Sign in again.");
    await signInAndOpenSettings(app);
    expect(notices()).toHaveLength(0);
    // One when the chat opened, and the settings' own two.
    expect(app.cliAgents.check).toHaveBeenCalledTimes(3);
  });

  it("drops the failed send's notice too, and keeps the message", async () => {
    const app = agentApp({ saved: claudeSaved });
    await button("Change agent or model: Claude Code");
    failsWith(app, "AGENT_SIGNED_OUT", "Your agent is signed out. Sign in again.");
    await say("Who is the hardest enemy?");
    await screen.findByText("Sign in again.");
    await signInAndOpenSettings(app);
    expect(notices()).toHaveLength(0);
    expect(box().value).toBe("Who is the hardest enemy?");
  });

  it("says nothing about a signed-out agent that isn't in use", async () => {
    agentApp({ saved: claudeSaved, states: { codex: SIGNED_OUT } });
    await button("Change agent or model: Claude Code");
    await openSettings();
    await settle();
    expect(notices()).toHaveLength(0);
  });

  it("keeps the early notice away once it is dismissed", async () => {
    agentApp({ saved: claudeSaved, states: { claude_code: SIGNED_OUT } });
    await screen.findByText("Sign in again.");
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    await settle();
    expect(notices()).toHaveLength(0);
  });

  const SIGNED_OUT_ERROR = "Your agent is signed out. Sign in again.";

  it("counts no check begun before the message was sent", async () => {
    const app = agentApp({ saved: claudeSaved });
    const checks = heldChecks(app);
    await waitFor(() => expect(checks.held.size).toBe(1));
    await say("Who is the hardest enemy?");
    await screen.findByText("Done.");
    await checks.answer({ claude_code: SIGNED_OUT });
    expect(notices()).toHaveLength(0);
  });

  it("keeps a failed send's notice when an older check says ready", async () => {
    const app = agentApp({ saved: claudeSaved });
    await button("Change agent or model: Claude Code");
    let fail = () => {};
    app.agent.sendMessage.mockImplementation(
      ({ prompt }) =>
        new Promise((_, reject) => {
          app.emit("agent.prompt", { turn_id: "one", text: prompt });
          fail = () => reject({ code: "AGENT_SIGNED_OUT", message: SIGNED_OUT_ERROR });
        }),
    );
    const checks = heldChecks(app);
    await say("Who is the hardest enemy?");
    await openMenu();
    await act(async () => fail());
    await checks.answer({ claude_code: READY });
    expect(notices()).toHaveLength(1);
  });

  it("stays dismissed when a check already running says signed out", async () => {
    const app = agentApp({ saved: claudeSaved, states: { claude_code: SIGNED_OUT } });
    await screen.findByText("Sign in again.");
    const checks = heldChecks(app);
    await openMenu();
    await closePicker();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    await checks.answer({ claude_code: SIGNED_OUT });
    expect(notices()).toHaveLength(0);
  });

  it("asks for no sign-in to an agent you switched away from", async () => {
    const app = agentApp({ saved: claudeSaved });
    await button("Change agent or model: Claude Code");
    failsWith(app, "AGENT_SIGNED_OUT", SIGNED_OUT_ERROR);
    await say("Who is the hardest enemy?");
    await screen.findByText("Sign in again.");
    app.cliAgents.check.mockImplementation(async (kind) => ({
      kind,
      state: kind === "codex" ? READY : SIGNED_OUT,
      models: [],
    }));
    const dialog = within(await openSettings());
    fireEvent.click(await dialog.findByRole("radio", { name: "Codex" }));
    await settle();
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    await button("Change agent or model: Codex");
    expect(notices()).toHaveLength(0);
    expect(box().value).toBe("Who is the hardest enemy?");
  });

  it("keeps another failure's notice when an agent is found ready", async () => {
    const app = agentApp({ saved: claudeSaved });
    await button("Change agent or model: Claude Code");
    failsWith(app, "INTERNAL", "made up");
    await say("Who is the hardest enemy?");
    await screen.findByText("That didn't work.");
    await signInAndOpenSettings(app);
    expect(screen.getByText("That didn't work.")).toBeTruthy();
  });

  it("keeps a failed send's notice while its own agent is still signed out", async () => {
    const app = agentApp({ saved: claudeSaved });
    await button("Change agent or model: Claude Code");
    failsWith(app, "AGENT_SIGNED_OUT", SIGNED_OUT_ERROR);
    await say("Who is the hardest enemy?");
    await screen.findByText("Sign in again.");
    app.cliAgents.check.mockImplementation(async (kind) => ({
      kind,
      state: kind === "codex" ? READY : SIGNED_OUT,
      models: [],
    }));
    const dialog = within(await openSettings());
    await settle();
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const notice = screen.getByText("Sign in again.").closest("[role='alert']");
    expect(notice?.textContent).toContain("then send it again.");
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

  const NEXT = "Your next message starts a new conversation.";
  async function failed(code: string, message: string, chatEnded = true) {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    failsWith(app, code, message, chatEnded);
    await say("Who is the hardest enemy?");
    return screen.getByRole("log", { name: "Conversation" });
  }

  it.each([
    ["AGENT_STOPPED", "The agent stopped before it finished"],
    ["AGENT_SIGNED_OUT", "Your agent is signed out. Sign in again."],
    ["AGENT_NOT_LIMITED", "Cartridge couldn't confirm the limits"],
    ["INTERNAL", "made up"],
  ])("says the next message starts over when the chat has ended: %s", async (code, message) => {
    const log = await failed(code, message);
    await waitFor(() =>
      expect(log.textContent).toContain(`${message.replace(/\.$/, "")}. ${NEXT}`),
    );
  });

  it("says nothing of the next message when the chat goes on", async () => {
    const log = await failed("INTERNAL", "made up", false);
    await waitFor(() => expect(log.textContent).toContain("made up"));
    expect(log.textContent).not.toContain("next message");
  });

  it.each([
    "This chat is too long. Your next message starts over.",
    "This chat is too long for the model. Start a new chat.",
  ])("adds nothing when the error already says what to do: %s", async (said) => {
    const log = await failed("AGENT_STOPPED", said);
    await waitFor(() => expect(log.textContent).toContain(said));
    expect(log.textContent).not.toContain(NEXT);
  });

  it("leaves the failure in the log to the log to announce", async () => {
    const log = await failed("INTERNAL", "made up");
    await waitFor(() => expect(log.textContent).toContain("The agent couldn't finish."));
    expect(within(log).queryByRole("alert")).toBeNull();
  });

  it.each([
    [true, `Stopped. ${NEXT}`],
    [false, "Stopped"],
  ])("says whether a stop ended the chat: %s", async (chatEnded, said) => {
    const log = await failed("TURN_CANCELLED", "Stopped", chatEnded);
    expect((await within(log).findByText(/^Stopped/)).textContent).toBe(said);
  });

  it("lets no agent be picked while a reply is coming, and says why", async () => {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    app.agent.sendMessage.mockImplementation(() => new Promise(() => {}));
    await say("Who is the hardest enemy?");
    const choice = await pickClaude();
    expect(choice.getAttribute("aria-disabled")).toBe("true");
    expect((await picker()).textContent).toContain("You can switch once the reply ends.");
  });

  it("says why a switch wasn't saved, until one is", async () => {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    app.cliAgents.choose.mockRejectedValueOnce({ code: "INTERNAL", message: "disk is full" });
    const pick = async () => fireEvent.click(await pickClaude());
    await pick();
    expect((await screen.findByRole("alert")).textContent).toContain("disk is full");

    await pick();
    await button("Change agent or model: Claude Code");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("closes the menu on Escape without stopping the reply", async () => {
    const app = agentApp({ saved: codexSaved });
    await button("Change agent or model: Codex · made-up-model");
    app.agent.sendMessage.mockImplementation(() => new Promise(() => {}));
    const cancel = vi.spyOn(app.agent, "cancelTurn");
    await say("Who is the hardest enemy?");
    await openMenu();
    await closePicker();
    expect(cancel).not.toHaveBeenCalled();
  });
});

describe("usage", () => {
  it("is neither saved, logged nor sent anywhere", async () => {
    const limit = { minutes: 300, model: null, usedPercent: 87, resetsAt: 4_102_444_805 };
    const usage = { limits: [limit], tokens: { used: 54_321, window: 654_321 } };
    const levels = ["debug", "info", "log", "warn", "error"] as const;
    const logs = levels.map((level) => vi.spyOn(console, level));
    const planUsage = vi.fn(async () => ({ status: "limits" as const, limits: [limit] }));
    const app = agentApp({ saved: codexSaved, planUsage });
    app.agent.sendMessage.mockImplementation(async ({ prompt }) => {
      app.emit("agent.prompt", { turn_id: "one", text: prompt });
      app.emit("agent.message", { turn_id: "one", content: "Done.", done: true });
      return { turn_id: "one", content: "Done.", tool_calls: 0, usage };
    });
    await button("Change agent or model: Codex · made-up-model");
    await say("Who is the hardest enemy?");
    await screen.findByText("87% of your 5-hour limit is used.");
    await openMenu();
    expect((await picker()).textContent).toContain("54,321 of 654,321 tokens");
    await closePicker();
    await say("And the weakest?");
    await settle();

    const host = [app.invoke, app.agent.sendMessage, app.agent.configure, app.cliAgents.choose];
    const left = JSON.stringify([
      Object.entries(localStorage),
      Object.entries(sessionStorage),
      [...host, ...logs].map((spy) => spy.mock.calls),
    ]);
    expect(left).toContain("And the weakest?");
    expect(left).not.toMatch(/usedPercent|resetsAt|4102444805|54,?321|87%/);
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
    fireEvent.change(await dialog.findByRole("combobox", { name: "Model" }), {
      target: { value: "made-up-local" },
    });
    fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

    expect(await dialog.findByRole("button", { name: /· In use$/ })).toBeTruthy();
    expect(agent.configure).toHaveBeenCalledTimes(1);
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    expect(await button("Change agent or model: made-up-local")).toBeTruthy();
  });

  it("says Saved, read out, after a change to the API setup in use", async () => {
    const saved: AgentStatus = {
      ...NOTHING_SAVED,
      configured: true,
      provider: "gemini",
      model: "made-up",
    };
    const { agent } = agentApp({ saved });
    await button("Change agent or model: made-up");
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: /API key or a local model/ }));
    const field = await dialog.findByRole("combobox", { name: "Model" });
    fireEvent.change(field, { target: { value: "made-up-two" } });
    // Read out only if the words arrive in an <output> that was already there.
    const connect = dialog.getByRole("button", { name: "Connect" });
    const said = connect.parentElement?.querySelector("output");
    expect(said?.textContent).toBe("");
    expect(dialog.queryByText("Saved")).toBeNull();

    fireEvent.click(connect);
    await waitFor(() => expect(said?.textContent).toBe("Saved"));
    expect(agent.configure).toHaveBeenCalledTimes(1);
    fireEvent.change(field, { target: { value: "made-up-three" } });
    expect(said?.textContent).toBe("");
  });

  it("doesn't say Saved about what was typed while it saved", async () => {
    const saved: AgentStatus = {
      ...NOTHING_SAVED,
      configured: true,
      provider: "gemini",
      model: "made-up",
    };
    const { agent } = agentApp({ saved });
    let finish = (_: AgentStatus) => {};
    agent.configure.mockImplementation(
      () =>
        new Promise((done) => {
          finish = done;
        }),
    );
    await button("Change agent or model: made-up");
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: /API key or a local model/ }));
    const field = await dialog.findByRole("combobox", { name: "Model" });
    const connect = dialog.getByRole("button", { name: "Connect" });
    fireEvent.click(connect);
    await waitFor(() => expect(agent.configure).toHaveBeenCalledTimes(1));
    fireEvent.change(field, { target: { value: "made-up-two" } });
    finish(saved);
    await waitFor(() => expect(connect.getAttribute("aria-disabled")).not.toBe("true"));
    await settle();
    expect(connect.closest("form")?.querySelector("output")?.textContent).toBe("");
  });

  it("stays open while the API form saves", async () => {
    const { agent } = agentApp({ saved: codexSaved });
    agent.configure.mockImplementation(() => new Promise(() => {}));
    await button("Change agent or model: Codex · made-up-model");
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: "Use an API key or a local model" }));
    fireEvent.change(await dialog.findByRole("combobox", { name: "Model" }), {
      target: { value: "made-up-local" },
    });
    fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    await settle();
    expect(screen.queryByRole("dialog")).toBeTruthy();
    expect(dialog.getByRole("button", { name: "Close" }).getAttribute("aria-disabled")).toBe(
      "true",
    );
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
