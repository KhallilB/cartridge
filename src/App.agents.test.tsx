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
import type { AgentStatus, CliState, StudioEvent } from "./ipc/types";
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
}

/** A desktop app with made-up agent programs, each ready unless told. */
function agentApp({ saved = NOTHING_SAVED }: Setup = {}) {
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
      state: READY,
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
  render(<App client={client} initialProjectId={FAKE_PROJECT_ID} />);
  return { agent, cliAgents };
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

describe("the agent in use", () => {
  it("shows agent and model beside the message box and on the rail", async () => {
    agentApp({ saved: codexSaved });
    expect(await button("Agent settings: Codex · made-up-model")).toBeTruthy();
    const rail = await button("Agent settings");
    expect(rail.getAttribute("aria-description")).toBe("Codex · made-up-model is set up");
  });
});

describe("Agent settings", () => {
  it("shows the agents, the terminal rows and the two folded parts, from the top", async () => {
    agentApp({ saved: codexSaved });
    await button("Agent settings: Codex · made-up-model");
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
    await button("Agent settings: Codex · made-up-model");
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: "Use an API key or a local model" }));
    fireEvent.change(await dialog.findByRole("textbox", { name: "Model" }), {
      target: { value: "made-up-local" },
    });
    fireEvent.click(dialog.getByRole("button", { name: "Connect" }));

    expect(await dialog.findByRole("button", { name: /· In use$/ })).toBeTruthy();
    expect(agent.configure).toHaveBeenCalledTimes(1);
    fireEvent.click(dialog.getByRole("button", { name: "Close" }));
    expect(await button("Agent settings: made-up-local")).toBeTruthy();
  });

  it("stays open while the API form saves", async () => {
    const { agent } = agentApp({ saved: codexSaved });
    agent.configure.mockImplementation(() => new Promise(() => {}));
    await button("Agent settings: Codex · made-up-model");
    const dialog = within(await openSettings());
    fireEvent.click(dialog.getByRole("button", { name: "Use an API key or a local model" }));
    fireEvent.change(await dialog.findByRole("textbox", { name: "Model" }), {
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
    await button("Agent settings: Codex · made-up-model");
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
    await button("Agent settings: Codex · made-up-model");
    await openSettings();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Find a record"]')).toBeNull();
  });

  it("is absent in the browser preview, which has no server", () => {
    render(<App client={createPreviewStudioClient()} />);
    expect(screen.queryByRole("button", { name: "Agent settings…" })).toBeNull();
  });
});
