// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
      cli: null,
      effort: null,
    })),
    status: vi.fn(
      async (): Promise<AgentStatus> => ({
        configured: false,
        provider: null,
        model: null,
        base_url: null,
        has_key: false,
        cli: null,
        effort: null,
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
    findLocalModels: vi.fn(async () => []),
    listModels: vi.fn(async () => []),
    ...overrides,
  };
}

describe("AgentOnboarding", () => {
  it("submits provider config via agent_configure, clears secret immediately, and writes no storage", async () => {
    const agent = makeAgent();
    const onConfigured = vi.fn();
    render(<AgentOnboarding agent={agent} onConfigured={onConfigured} />);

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
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);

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
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);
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
          cli: null,
          effort: null,
        }}
        onConfigured={vi.fn()}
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
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);

    const keyInput = screen.getByLabelText("API key") as HTMLInputElement;
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-sonnet-4" } });
    fireEvent.change(keyInput, { target: { value: "bad-secret" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    expect(keyInput.value).toBe("");
    expect((await screen.findByRole("alert")).textContent).toContain("invalid api key");
  });

  it("tests the entered settings without saving them, and keeps the typed key for Connect", async () => {
    const agent = makeAgent();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);

    const keyInput = screen.getByLabelText("API key") as HTMLInputElement;
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-sonnet-4" } });
    fireEvent.change(keyInput, { target: { value: "sk-test-key" } });
    fireEvent.click(screen.getByRole("button", { name: "Test connection" }));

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
  });

  it("forgets a typed key when the provider changes, so it is never sent to the new one", async () => {
    const agent = makeAgent();
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-x" } });
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant-KEY" } });
    fireEvent.click(screen.getByRole("button", { name: "Test connection" }));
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
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-x" } });
    fireEvent.click(screen.getByRole("button", { name: "Test connection" }));
    await screen.findByText(/press connect to save/i);

    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "claude-y" } });
    expect(screen.queryByText(/press connect to save/i)).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Test connection" }));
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
          cli: null,
          effort: null,
        }}
        onConfigured={vi.fn()}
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

  const localSetup = {
    configured: false,
    provider: "open_ai_compatible" as const,
    model: null,
    base_url: null,
    has_key: false,
    cli: null,
    effort: null,
  };

  it("fills in a model found on this computer, and drops a key typed for another endpoint", async () => {
    const agent = makeAgent({
      findLocalModels: vi.fn(async () => [
        { server: "Ollama", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen3:8b" },
        { server: "LM Studio", baseUrl: "http://127.0.0.1:1234/v1", model: "gemma-3" },
      ]),
    });
    render(<AgentOnboarding agent={agent} initialStatus={localSetup} onConfigured={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-remote" } });

    fireEvent.click(screen.getByRole("button", { name: "Find local models" }));
    fireEvent.click(await screen.findByRole("button", { name: "Use gemma-3 from LM Studio" }));
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith({
        provider: "open_ai_compatible",
        model: "gemma-3",
        base_url: "http://127.0.0.1:1234/v1",
        api_key: null,
      }),
    );
  });

  it("says what to do when no local model is found, and shows why a search failed", async () => {
    const findLocalModels = vi.fn(async () => []);
    render(
      <AgentOnboarding
        agent={makeAgent({ findLocalModels })}
        initialStatus={localSetup}
        onConfigured={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Find local models" }));
    expect(await screen.findByText(/start ollama or lm studio/i)).toBeTruthy();

    findLocalModels.mockRejectedValueOnce({ code: "INTERNAL", message: "no network client" });
    fireEvent.click(screen.getByRole("button", { name: "Find local models" }));
    expect((await screen.findByRole("alert")).textContent).toContain("no network client");
  });

  it("ignores pending local model search results after switching to a cloud provider", async () => {
    let resolveSearch:
      | ((models: { server: string; baseUrl: string; model: string }[]) => void)
      | undefined;
    const findLocalModels = vi.fn(
      () =>
        new Promise<{ server: string; baseUrl: string; model: string }[]>((resolve) => {
          resolveSearch = resolve;
        }),
    );
    render(
      <AgentOnboarding
        agent={makeAgent({ findLocalModels })}
        initialStatus={localSetup}
        onConfigured={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Find local models" }));
    fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
    const option = await screen.findByRole("option", { name: "Anthropic" });
    fireEvent.pointerDown(option, { pointerType: "mouse" });
    fireEvent.click(option, { detail: 1 });
    await waitFor(() =>
      expect(screen.getByRole("combobox", { name: "Provider" }).textContent).toContain("Anthropic"),
    );

    resolveSearch?.([
      { server: "Ollama", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen3:8b" },
    ]);
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(screen.queryByRole("list", { name: "Local models" })).toBeNull();
    expect((screen.getByLabelText("Model") as HTMLInputElement).value).toBe("");
    expect((screen.getByLabelText("Endpoint URL (optional)") as HTMLInputElement).value).toBe("");
  });
});

const named = (id: string, name = id) => ({
  id,
  name,
  isDefault: false,
  efforts: [],
  defaultEffort: null,
});

const modelBox = () => screen.getByRole("combobox", { name: "Model" }) as HTMLInputElement;
const typeKey = (value: string) =>
  fireEvent.change(screen.getByLabelText("API key"), { target: { value } });
const rows = () => screen.queryAllByRole("option").map((row) => row.textContent);

describe("AgentOnboarding model list", () => {
  it("reads the list when the model box is entered, not on each key, and picks from it", async () => {
    const listModels = vi.fn(async () => [
      named("made-up-one", "Made Up One"),
      named("made-up-two"),
    ]);
    const agent = makeAgent({ listModels });
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);
    typeKey("made-up");
    typeKey("made-up-key");
    expect(listModels).not.toHaveBeenCalled();

    fireEvent.focus(modelBox());
    await screen.findByRole("option", { name: /Made Up One/ });
    fireEvent.blur(modelBox());
    fireEvent.focus(modelBox());
    expect(listModels.mock.calls).toEqual([
      [{ provider: "anthropic", base_url: null, api_key: "made-up-key" }],
    ]);

    fireEvent.click(screen.getByRole("option", { name: /Made Up One/ }));
    expect(modelBox().value).toBe("made-up-one");
    expect(screen.getByRole("option", { name: /Made Up One/ }).getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith(
        expect.objectContaining({ model: "made-up-one", api_key: "made-up-key" }),
      ),
    );
  });

  it("still takes a typed name, and works by keyboard without sending the form", async () => {
    const agent = makeAgent({
      listModels: vi.fn(async () => [named("made-up-one"), named("made-up-two")]),
    });
    render(<AgentOnboarding agent={agent} onConfigured={vi.fn()} />);
    typeKey("made-up-key");
    fireEvent.change(modelBox(), { target: { value: "made-up-gone" } });
    fireEvent.focus(modelBox());
    // A saved name the provider doesn't list hides nothing.
    await waitFor(() => expect(rows()).toEqual(["made-up-one", "made-up-two"]));

    fireEvent.change(modelBox(), { target: { value: "TWO" } });
    expect(rows()).toEqual(["made-up-two"]);
    fireEvent.change(modelBox(), { target: { value: "my-own-model" } });
    expect(rows()).toEqual([]);

    fireEvent.change(modelBox(), { target: { value: "made" } });
    fireEvent.keyDown(modelBox(), { key: "ArrowUp" });
    const active = modelBox().getAttribute("aria-activedescendant") ?? "";
    expect(document.getElementById(active)?.textContent).toBe("made-up-two");
    fireEvent.keyDown(modelBox(), { key: "ArrowDown" });
    // Not prevented means the browser would send the form.
    expect(fireEvent.keyDown(modelBox(), { key: "Enter" })).toBe(false);
    expect(modelBox().value).toBe("made-up-one");
    expect(fireEvent.keyDown(modelBox(), { key: "Enter" })).toBe(true);
    expect(agent.configure).not.toHaveBeenCalled();
  });

  const local = {
    configured: false,
    provider: "open_ai_compatible" as const,
    model: "made-up-saved",
    base_url: "http://127.0.0.1:9/v1",
    has_key: false,
    cli: null,
    effort: null,
  };
  type Found = ReturnType<typeof named>[];
  /** A list that answers when told to. */
  const later = () => {
    let answer = (_: Found) => {};
    const reply = new Promise<Found>((done) => {
      answer = done;
    });
    return { reply, answer: (found: Found) => act(async () => answer(found)) };
  };
  const said = (words: RegExp) => screen.findByText(words);

  it("a failed list leaves the box usable, says why, and is tried again", async () => {
    const listModels = vi.fn().mockRejectedValue({
      code: "PROVIDER_ERROR",
      message: "This address has no model list.",
    });
    const agent = makeAgent({ listModels });
    render(<AgentOnboarding agent={agent} initialStatus={local} onConfigured={vi.fn()} />);
    fireEvent.focus(modelBox());
    await said(/couldn't list models\. this address has no model list\. you can still type/i);
    expect(screen.queryByRole("alert")).toBeNull();

    fireEvent.change(modelBox(), { target: { value: "my-own-model" } });
    fireEvent.click(screen.getByRole("button", { name: "Test connection" }));
    await said(/press connect to save/i);
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await waitFor(() =>
      expect(agent.configure).toHaveBeenCalledWith(
        expect.objectContaining({ model: "my-own-model" }),
      ),
    );

    listModels.mockResolvedValue([named("made-up-one")]);
    fireEvent.focus(modelBox());
    await screen.findByRole("option", { name: "made-up-one" });
    expect(screen.queryByText(/couldn't list/i)).toBeNull();
  });

  it("takes typing while the list loads, and says when it is empty or has no match", async () => {
    const slow = later();
    const listModels = vi.fn(() => slow.reply);
    const { unmount } = render(
      <AgentOnboarding
        agent={makeAgent({ listModels })}
        initialStatus={local}
        onConfigured={vi.fn()}
      />,
    );
    fireEvent.focus(modelBox());
    fireEvent.focus(modelBox());
    await said(/listing models/i);
    fireEvent.change(modelBox(), { target: { value: "typed-meanwhile" } });
    await slow.answer([named("made-up-one")]);
    expect(listModels).toHaveBeenCalledTimes(1);
    expect(modelBox().value).toBe("typed-meanwhile");
    await said(/no listed model matches/i);
    unmount();

    render(<AgentOnboarding agent={makeAgent()} initialStatus={local} onConfigured={vi.fn()} />);
    fireEvent.focus(modelBox());
    await said(/the provider lists no models/i);
  });

  it.each([
    ["the key", () => typeKey("made-up-other")],
    [
      "the address",
      () =>
        fireEvent.change(screen.getByLabelText("Endpoint URL (optional)"), {
          target: { value: "http://127.0.0.1:10/v1" },
        }),
    ],
    [
      "the provider",
      async () => {
        fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
        const option = await screen.findByRole("option", { name: "OpenAI" });
        fireEvent.pointerDown(option, { pointerType: "mouse" });
        fireEvent.click(option, { detail: 1 });
      },
    ],
  ])("ignores a list asked for before %s changed", async (_, change) => {
    const [before, after] = [later(), later()];
    const listModels = vi.fn().mockReturnValueOnce(before.reply).mockReturnValue(after.reply);
    render(
      <AgentOnboarding
        agent={makeAgent({ listModels })}
        initialStatus={local}
        onConfigured={vi.fn()}
      />,
    );
    fireEvent.focus(modelBox());
    await change();
    await before.answer([named("made-up-stale")]);
    expect(screen.queryByRole("option", { name: "made-up-stale" })).toBeNull();

    typeKey("made-up-key");
    fireEvent.focus(modelBox());
    await after.answer([named("made-up-fresh")]);
    expect(rows()).toEqual(["made-up-fresh"]);
  });

  it("says what it still needs, without asking a provider for a bad address", async () => {
    const listModels = vi.fn().mockRejectedValue({
      code: "INVALID_PARAMS",
      message: "api_key is required",
    });
    render(<AgentOnboarding agent={makeAgent({ listModels })} onConfigured={vi.fn()} />);
    fireEvent.focus(modelBox());
    await said(/^enter an api key to list models/i);

    const address = screen.getByLabelText("Endpoint URL (optional)");
    fireEvent.change(address, { target: { value: "http://example.com/v1" } });
    listModels.mockClear();
    fireEvent.focus(modelBox());
    await said(/must use https/i);
    expect(listModels).not.toHaveBeenCalled();
  });
});
