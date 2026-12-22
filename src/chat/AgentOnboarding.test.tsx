// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentAccess } from "../ipc/client";
import type { AgentStatus } from "../ipc/types";
import { AgentOnboarding } from "./AgentOnboarding";

beforeEach(() => {
  vi.spyOn(Storage.prototype, "setItem");
});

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
      has_key: Boolean(input.api_key),
    })),
    status: vi.fn(
      async (): Promise<AgentStatus> => ({
        configured: false,
        provider: null,
        model: null,
        base_url: null,
        has_key: false,
      }),
    ),
    testConnection: vi.fn(async () => ({
      ok: true,
      provider: "anthropic" as const,
      model: "claude",
    })),
    sendMessage: vi.fn(async () => ({ turn_id: "turn-1", content: "ok", tool_calls: 0 })),
    cancelTurn: vi.fn(async () => false),
    newChat: vi.fn(async () => {}),
    ...overrides,
  };
}

describe("AgentOnboarding", () => {
  it("submits provider config via agent_configure, clears secret immediately, and writes no storage", async () => {
    const agent = makeAgent();
    const onConfigured = vi.fn();
    render(<AgentOnboarding agent={agent} onConfigured={onConfigured} onSkip={vi.fn()} />);

    const modelInput = screen.getByLabelText("Model") as HTMLInputElement;
    const keyInput = screen.getByLabelText("API key") as HTMLInputElement;
    expect(keyInput.type).toBe("password");

    fireEvent.change(modelInput, { target: { value: "claude-sonnet-4" } });
    fireEvent.change(keyInput, { target: { value: "sk-ant-secret-123" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    // Cleared synchronously before the async promise settles.
    expect(keyInput.value).toBe("");

    await waitFor(() => expect(onConfigured).toHaveBeenCalledTimes(1));
    expect(agent.configure).toHaveBeenCalledWith({
      provider: "anthropic",
      model: "claude-sonnet-4",
      base_url: null,
      api_key: "sk-ant-secret-123",
    });
    expect(Storage.prototype.setItem).not.toHaveBeenCalled();
  });

  it("fails closed when model is empty and forwards null api_key so backend can reuse saved keys", async () => {
    const agent = makeAgent();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} onSkip={vi.fn()} />);

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "   " } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    expect((await screen.findByRole("alert")).textContent).toMatch(/model/i);
    expect(agent.configure).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-sonnet-4" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith({
        provider: "anthropic",
        model: "claude-sonnet-4",
        base_url: null,
        api_key: null,
      }),
    );
  });

  it("keeps a typed key when another field needs fixing first", async () => {
    const agent = makeAgent();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} onSkip={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-new" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await screen.findByRole("alert");

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "m" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith(expect.objectContaining({ api_key: "sk-new" })),
    );
  });

  it("does not send a new provider's key to the previous provider's endpoint", async () => {
    const agent = makeAgent();
    render(
      <AgentOnboarding
        agent={agent}
        initialStatus={{
          configured: true,
          provider: "open_ai_compatible",
          model: "m",
          base_url: "https://proxy.example/v1",
          has_key: true,
        }}
        onConfigured={vi.fn()}
        onSkip={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
    const option = await screen.findByRole("option", { name: "Anthropic" });
    fireEvent.pointerDown(option, { pointerType: "mouse" });
    fireEvent.click(option, { detail: 1 });
    await waitFor(() =>
      expect(screen.getByRole("combobox", { name: "Provider" }).textContent).toContain("Anthropic"),
    );
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith({
        provider: "anthropic",
        model: "m",
        base_url: null,
        api_key: "sk-ant",
      }),
    );
  });

  it("clears secret and shows inline error when agent_configure rejects", async () => {
    const agent = makeAgent({
      configure: vi.fn(async () => {
        throw { code: "INVALID_PARAMS", message: "invalid api key" };
      }),
    });
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} onSkip={vi.fn()} />);

    const keyInput = screen.getByLabelText("API key") as HTMLInputElement;
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-sonnet-4" } });
    fireEvent.change(keyInput, { target: { value: "bad-secret" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    expect(keyInput.value).toBe("");
    expect((await screen.findByRole("alert")).textContent).toContain("invalid api key");
  });

  it("tests the entered settings without saving them, and keeps the typed key for Connect", async () => {
    const agent = makeAgent();
    const onSkip = vi.fn();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} onSkip={onSkip} />);

    const keyInput = screen.getByLabelText("API key") as HTMLInputElement;
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-sonnet-4" } });
    fireEvent.change(keyInput, { target: { value: "sk-test-key" } });
    fireEvent.click(screen.getByRole("button", { name: "Test Connection" }));

    await waitFor(() =>
      expect(agent.testConnection).toHaveBeenCalledWith({
        provider: "anthropic",
        model: "claude-sonnet-4",
        base_url: null,
        api_key: "sk-test-key",
      }),
    );
    expect(await screen.findByText(/connected.*press connect to save/i)).toBeTruthy();
    expect(agent.configure).not.toHaveBeenCalled();
    expect(keyInput.value).toBe("sk-test-key");

    fireEvent.click(screen.getByRole("button", { name: /Skip/i }));
    expect(onSkip).toHaveBeenCalledTimes(1);
  });

  it("forgets a typed key when the provider changes, so it is never sent to the new one", async () => {
    const agent = makeAgent();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} onSkip={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-x" } });
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant-KEY" } });
    fireEvent.click(screen.getByRole("button", { name: "Test Connection" }));
    await screen.findByText(/press connect to save/i);

    fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
    const option = await screen.findByRole("option", { name: "OpenAI" });
    fireEvent.pointerDown(option, { pointerType: "mouse" });
    fireEvent.click(option, { detail: 1 });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith(
        expect.objectContaining({ provider: "open_ai", api_key: null }),
      ),
    );
  });

  it("hides the connection-ready notice once a field changes", async () => {
    const agent = makeAgent();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} onSkip={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-x" } });
    fireEvent.click(screen.getByRole("button", { name: "Test Connection" }));
    await screen.findByText(/press connect to save/i);

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-y" } });
    expect(screen.queryByText(/press connect to save/i)).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Test Connection" }));
    await screen.findByText(/press connect to save/i);
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-other" } });
    expect(screen.queryByText(/press connect to save/i)).toBeNull();
  });

  it("rejects non-https remote base URLs and allows loopback http for open_ai_compatible", async () => {
    const agent = makeAgent();
    render(
      <AgentOnboarding
        agent={agent}
        initialStatus={{
          configured: false,
          provider: "open_ai_compatible",
          model: "qwen2.5-coder",
          base_url: null,
          has_key: false,
        }}
        onConfigured={vi.fn()}
        onSkip={vi.fn()}
      />,
    );

    const urlInput = screen.getByLabelText("Endpoint URL (optional)");
    fireEvent.change(urlInput, { target: { value: "http://example.com/v1" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    expect((await screen.findByRole("alert")).textContent).toMatch(/https/i);
    expect(agent.configure).not.toHaveBeenCalled();

    fireEvent.change(urlInput, { target: { value: "http://127.0.0.1:11434/v1" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() => expect(agent.configure).toHaveBeenCalledTimes(1));
    expect(agent.configure).toHaveBeenCalledWith({
      provider: "open_ai_compatible",
      model: "qwen2.5-coder",
      base_url: "http://127.0.0.1:11434/v1",
      api_key: null,
    });
  });

  it("discovers loopback local models and prefills model and endpoint", async () => {
    const discoverLocal = vi.fn(async () => [
      { runtime: "Ollama", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-coder:7b" },
    ]);
    const agent = makeAgent({ discoverLocal });
    render(
      <AgentOnboarding
        agent={agent}
        initialStatus={{
          configured: false,
          provider: "open_ai_compatible",
          model: null,
          base_url: null,
          has_key: false,
        }}
        onConfigured={vi.fn()}
        onSkip={vi.fn()}
      />,
    );

    await waitFor(() => expect(discoverLocal).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect((screen.getByLabelText("Model") as HTMLInputElement).value).toBe("qwen2.5-coder:7b"),
    );
    expect((screen.getByLabelText("Endpoint URL (optional)") as HTMLInputElement).value).toBe(
      "http://127.0.0.1:11434/v1",
    );
    expect(screen.getByRole("combobox", { name: "Detected model" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Scan again" }));
    await waitFor(() => expect(discoverLocal).toHaveBeenCalledTimes(2));
  });

  it("ignores pending local discovery results after switching to a cloud provider", async () => {
    let resolveDiscovery:
      | ((models: { runtime: string; baseUrl: string; model: string }[]) => void)
      | undefined;
    const discoverLocal = vi.fn(
      () =>
        new Promise<{ runtime: string; baseUrl: string; model: string }[]>((resolve) => {
          resolveDiscovery = resolve;
        }),
    );
    const agent = makeAgent({ discoverLocal });
    render(
      <AgentOnboarding
        agent={agent}
        initialStatus={{
          configured: false,
          provider: "open_ai_compatible",
          model: null,
          base_url: null,
          has_key: false,
        }}
        onConfigured={vi.fn()}
        onSkip={vi.fn()}
      />,
    );

    await waitFor(() => expect(discoverLocal).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
    const option = await screen.findByRole("option", { name: "Anthropic" });
    fireEvent.pointerDown(option, { pointerType: "mouse" });
    fireEvent.click(option, { detail: 1 });
    await waitFor(() =>
      expect(screen.getByRole("combobox", { name: "Provider" }).textContent).toContain("Anthropic"),
    );

    resolveDiscovery?.([
      { runtime: "Ollama", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-coder:7b" },
    ]);
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect((screen.getByLabelText("Model") as HTMLInputElement).value).toBe("");
    expect((screen.getByLabelText("Endpoint URL (optional)") as HTMLInputElement).value).toBe("");
    expect(screen.queryByRole("combobox", { name: "Detected model" })).toBeNull();
  });
});
