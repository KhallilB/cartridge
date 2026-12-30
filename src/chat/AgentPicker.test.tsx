// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentAccess, CliAgentAccess, McpAccess } from "../ipc/client";
import type { AgentStatus, CliAgent, CliKind, CliModel, CliState, Effort } from "../ipc/types";
import { AgentPicker } from "./AgentPicker";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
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
const API_SAVED: AgentStatus = {
  ...NOTHING_SAVED,
  configured: true,
  provider: "open_ai_compatible",
  model: "made-up-local",
  base_url: "http://127.0.0.1:1/v1",
};

const ready = (more: Partial<CliState & { status: "ready" }> = {}): CliState => ({
  status: "ready",
  billing: "sign_in",
  signInEnds: null,
  ...more,
});
const model = (id: string, name: string, isDefault = false): CliModel => ({
  id,
  name,
  isDefault,
  efforts: [],
  defaultEffort: null,
});

type Looks = Partial<Record<CliKind, { state?: CliState; models?: CliModel[] }>>;

/** Each agent is ready, with no list of models, unless a test says otherwise. */
function makeAgents(looks: Looks = {}): CliAgentAccess {
  return {
    check: vi.fn(async (kind: CliKind): Promise<CliAgent> => {
      return { kind, state: ready(), models: [], ...looks[kind] };
    }),
    choose: vi.fn(async (cli, chosen, effort) => ({
      ...NOTHING_SAVED,
      configured: true,
      cli,
      model: chosen,
      effort,
    })),
    chooseFirst: vi.fn(),
    pickProgram: vi.fn(async () => null),
  };
}

function show(agents: CliAgentAccess, status: AgentStatus = NOTHING_SAVED) {
  const onStatus = vi.fn();
  const onBusyChange = vi.fn();
  const agent = {
    findLocalModels: vi.fn(async () => []),
    listModels: vi.fn(async () => ({ models: [], partial: false })),
    configure: vi.fn(() => new Promise(() => {})),
  } as unknown as AgentAccess;
  const screenWith = (access: CliAgentAccess) => (
    <AgentPicker
      agents={access}
      agent={agent}
      status={status}
      onStatus={onStatus}
      onBusyChange={onBusyChange}
    />
  );
  const { rerender } = render(screenWith(agents));
  /** Asks every agent again, as a new way to them would. */
  const askAgain = (access: CliAgentAccess) => rerender(screenWith(access));
  return { onStatus, onBusyChange, askAgain };
}

/** An answer the test gives when it likes. */
function held<T>() {
  let give: (value: T) => void = () => {};
  const promise = new Promise<T>((resolve) => {
    give = resolve;
  });
  return { promise, give };
}
const codex = (state: CliState): CliAgent => ({ kind: "codex", state, models: [] });
/** The row's one <output>, which screen readers read out as it changes. */
const output = () => screen.getByRole("group", { name: "Codex" }).querySelector("output");
const codexSays = () => output()?.textContent;

const row = (name: "Claude Code" | "Codex") => within(screen.getByRole("group", { name }));
const radio = (name: string) => screen.getByRole("radio", { name });
const checked = (name: string) => radio(name).getAttribute("aria-checked") === "true";

async function pickModel(name: "Claude Code" | "Codex", option: string) {
  fireEvent.click(await row(name).findByRole("combobox", { name: `${name} model` }));
  const found = await screen.findByRole("option", { name: option });
  fireEvent.pointerDown(found, { pointerType: "mouse" });
  fireEvent.click(found, { detail: 1 });
}

describe("AgentPicker", () => {
  it.each<[string, CliState, string]>([
    ["a sign-in", ready(), "Ready"],
    ["an API key", ready({ billing: "api_key" }), "Ready · uses an API key"],
    ["another service", ready({ billing: "other" }), "Ready · uses another service"],
  ])("offers the models of an agent that is ready with %s", async (_, state, words) => {
    show(makeAgents({ codex: { state } }));
    expect(await row("Codex").findByText(words)).toBeTruthy();
    expect(row("Codex").getByRole("combobox", { name: "Codex model" })).toBeTruthy();
    expect(screen.queryByText(/sign.in/i)).toBeNull();
  });

  it.each<[CliKind, "Claude Code" | "Codex", string]>([
    ["claude_code", "Claude Code", "claude auth login"],
    ["codex", "Codex", "codex login"],
  ])("gives the sign-in command for a signed out %s", async (kind, name, command) => {
    show(makeAgents({ [kind]: { state: { status: "signed_out" } } }));
    expect(await row(name).findByText("Sign in again")).toBeTruthy();
    expect(row(name).getByText(command)).toBeTruthy();
    expect(row(name).getByRole("button", { name: `Check ${name} again` })).toBeTruthy();
    expect((radio(name) as HTMLElement).getAttribute("aria-disabled")).toBe("true");
  });

  it("gives the install address to copy, since the window can't open a page", async () => {
    show(makeAgents({ codex: { state: { status: "not_found" } } }));
    expect(await row("Codex").findByText("Not found on this computer")).toBeTruthy();
    expect(row("Codex").getByText("https://developers.openai.com/codex/cli")).toBeTruthy();
    expect(row("Codex").getByRole("button", { name: "Copy Codex install address" })).toBeTruthy();
    expect(row("Codex").queryByRole("link")).toBeNull();
  });

  it("says why an agent can't be used", async () => {
    const reason = "Cartridge can't limit this version of Codex to its own tools.";
    show(makeAgents({ codex: { state: { status: "unusable", reason } } }));
    expect(await row("Codex").findByText("Can't be used here yet")).toBeTruthy();
    expect(row("Codex").getByText(reason)).toBeTruthy();
    expect(row("Codex").queryByRole("combobox")).toBeNull();
    expect(row("Codex").getByRole("button", { name: "Check Codex again" })).toBeTruthy();
    // The program found may be the wrong one, such as an old copy.
    expect(row("Codex").getByRole("button", { name: "Choose the Codex program…" })).toBeTruthy();
  });

  it("says how to build the helper only when it is missing", async () => {
    show(makeAgents({ codex: { state: { status: "helper_missing" } } }));
    expect(await row("Codex").findByText("Cartridge's helper is missing")).toBeTruthy();
    expect(screen.getByText("cargo build -p mcp-stdio-shim")).toBeTruthy();
    cleanup();
    show(makeAgents());
    await row("Codex").findByText("Ready");
    expect(screen.queryByText("cargo build -p mcp-stdio-shim")).toBeNull();
  });

  it("warns once when the helper is missing for the chat and the terminal", async () => {
    const mcp = {
      connection: vi.fn(async () => ({ url: "u", manifestPath: "/m", shimPath: null })),
      outsideAgents: vi.fn(async () => []),
    } as unknown as McpAccess;
    const missing = { state: { status: "helper_missing" } } as const;
    render(
      <AgentPicker
        agents={makeAgents({ claude_code: missing, codex: missing })}
        agent={{} as AgentAccess}
        mcp={mcp}
        status={null}
        onStatus={vi.fn()}
      />,
    );
    await row("Codex").findByText("Cartridge's helper is missing");
    fireEvent.click(screen.getByRole("button", { name: "Set up by hand" }));
    await screen.findByRole("button", { name: "Copy address" });
    const warnings = () => document.querySelectorAll(".crt-slim-alert[data-tone='warning']");
    await waitFor(() => expect(warnings()).toHaveLength(1));
    expect(screen.getAllByText("cargo build -p mcp-stdio-shim")).toHaveLength(1);
  });

  it.each([
    [0, "Ready · sign-in ends Jan 27", true],
    [1, "Ready", false],
  ])("warns from seven days before a sign-in ends (+%is)", async (later, words, offered) => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2027, 0, 20, 12));
    const signInEnds = new Date(2027, 0, 27, 12, 0, later).toISOString();
    show(makeAgents({ claude_code: { state: ready({ signInEnds }) } }));
    expect(await row("Claude Code").findByText(words)).toBeTruthy();
    const how = row("Claude Code").queryByRole("button", { name: "Show me how" });
    expect(how !== null).toBe(offered);
    if (how) {
      fireEvent.click(how);
      expect(await row("Claude Code").findByText("claude auth login")).toBeTruthy();
    }
  });

  it("offers each agent's own models, and saves the one picked", async () => {
    const agents = makeAgents({
      claude_code: { models: [model("made-a", "Made A", true), model("made-b", "Made B")] },
      codex: { models: [model("made-c", "Made C", true), model("made-d", "Made D")] },
    });
    const { onStatus } = show(agents);
    await pickModel("Codex", "Made D");

    expect(screen.queryByRole("option", { name: "Made B" })).toBeNull();
    await waitFor(() => expect(onStatus).toHaveBeenCalled());
    expect(agents.choose).toHaveBeenCalledWith("codex", "made-d", null);
    expect(row("Claude Code").getByRole("combobox").textContent).toContain("Made A");
  });

  it.each<[Effort, Effort | null]>([
    ["high", "high"],
    ["max", null],
  ])("keeps a saved effort only for a model that lists it: %s", async (effort, kept) => {
    const other = { ...model("made-d", "Made D"), efforts: ["high"] as const };
    const agents = makeAgents({ codex: { models: [model("made-c", "Made C", true), other] } });
    show(agents, { ...NOTHING_SAVED, configured: true, cli: "codex", effort });
    await pickModel("Codex", "Made D");
    await waitFor(() => expect(agents.choose).toHaveBeenCalledWith("codex", "made-d", kept));
  });

  it("still offers the default model when the list can't be read", async () => {
    const agents = makeAgents();
    show(agents);
    const select = await row("Codex").findByRole("combobox");
    expect(select.textContent).toContain("Default model");
    fireEvent.click(radio("Codex"));
    await waitFor(() => expect(agents.choose).toHaveBeenCalledWith("codex", null, null));
  });

  it("shows the saved agent and model as chosen", async () => {
    const models = [model("made-a", "Made A", true), model("made-b", "Made B")];
    const saved = { ...NOTHING_SAVED, configured: true, cli: "codex" as const, model: "made-b" };
    show(makeAgents({ codex: { models } }), saved);
    expect((await row("Codex").findByRole("combobox")).textContent).toContain("Made B");
    expect(checked("Codex")).toBe(true);
    expect(checked("Claude Code")).toBe(false);
  });

  it("keeps an existing API setup selected", async () => {
    const agents = makeAgents();
    show(agents, API_SAVED);
    await row("Codex").findByText("Ready");

    expect(checked("Claude Code") || checked("Codex")).toBe(false);
    expect(agents.choose).not.toHaveBeenCalled();
    const fold = screen.getByRole("button", { name: /API key or a local model.*In use/ });
    fireEvent.click(fold);
    expect((await screen.findByLabelText("Model", { exact: true })).getAttribute("value")).toBe(
      "made-up-local",
    );
  });

  it("checks only the one agent again", async () => {
    const looks: Looks = { codex: { state: { status: "signed_out" } } };
    const agents = makeAgents(looks);
    show(agents);
    const again = await row("Codex").findByRole("button", { name: "Check Codex again" });
    vi.mocked(agents.check).mockClear();
    looks.codex = {};

    fireEvent.click(again);
    expect(await row("Codex").findByText("Ready")).toBeTruthy();
    expect(vi.mocked(agents.check).mock.calls).toEqual([["codex"]]);
  });

  it("shows what the desktop found once a program is chosen", async () => {
    const agents = makeAgents({ codex: { state: { status: "not_found" } } });
    show(agents);
    const choose = () => row("Codex").getByRole("button", { name: "Choose the Codex program…" });
    await row("Codex").findByRole("button", { name: "Choose the Codex program…" });

    // Cancelled first: nothing changes.
    fireEvent.click(choose());
    await waitFor(() => expect(agents.pickProgram).toHaveBeenCalledWith("codex"));
    expect(row("Codex").getByText("Not found on this computer")).toBeTruthy();

    vi.mocked(agents.pickProgram).mockResolvedValueOnce({
      kind: "codex",
      state: ready(),
      models: [],
    });
    fireEvent.click(choose());
    expect(await row("Codex").findByText("Ready")).toBeTruthy();
  });

  it("shows one agent while the other is still being checked", async () => {
    const agents = makeAgents();
    const ready = vi.mocked(agents.check).getMockImplementation();
    vi.mocked(agents.check).mockImplementation((kind) =>
      kind === "codex" ? new Promise(() => {}) : (ready?.(kind) ?? new Promise(() => {})),
    );
    show(agents);
    expect(await row("Claude Code").findByText("Ready")).toBeTruthy();
    expect(row("Codex").getByText("Checking…")).toBeTruthy();
  });

  it("keeps the choice when arrow keys are pressed in a model list", async () => {
    const agents = makeAgents();
    show(agents, { ...NOTHING_SAVED, configured: true, cli: "claude_code" });
    const select = await row("Claude Code").findByRole("combobox");
    await row("Codex").findByRole("combobox");
    select.focus();
    fireEvent.keyDown(select, { key: "ArrowDown" });
    fireEvent.keyDown(select, { key: "ArrowRight" });
    await new Promise((done) => setTimeout(done, 50));
    expect(agents.choose).not.toHaveBeenCalled();
  });

  it("has the terminal rows and the by-hand fold on the same screen", async () => {
    const mcp = {
      connection: vi.fn(async () => ({ url: "u", manifestPath: "/m", shimPath: "/s" })),
      outsideAgents: vi.fn(async () => []),
    } as unknown as McpAccess;
    const agent = {} as AgentAccess;
    render(
      <AgentPicker
        agents={makeAgents()}
        agent={agent}
        mcp={mcp}
        status={null}
        onStatus={vi.fn()}
      />,
    );
    expect(screen.getByRole("heading", { name: "Use Cartridge from your terminal" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Set up by hand" }));
    expect(await screen.findByRole("button", { name: "Copy address" })).toBeTruthy();
  });

  it("moves the choice with arrow keys only from a radio", async () => {
    const agents = makeAgents();
    show(agents, { ...NOTHING_SAVED, configured: true, cli: "claude_code" });
    const words = await row("Codex").findByText("Ready");
    await row("Claude Code").findByText("Ready");
    // The row takes the focus after Check again, and when its words are clicked.
    const group = screen.getByRole("group", { name: "Codex" });
    for (const from of [group, words]) {
      group.focus();
      fireEvent.keyDown(from, { key: "ArrowDown" });
    }
    await new Promise((done) => setTimeout(done, 50));
    expect(agents.choose).not.toHaveBeenCalled();

    radio("Claude Code").focus();
    fireEvent.keyDown(radio("Claude Code"), { key: "ArrowDown" });
    await waitFor(() => expect(agents.choose).toHaveBeenCalledWith("codex", null, null));
  });

  it("treats an end date it can't read as no date", async () => {
    show(makeAgents({ codex: { state: ready({ signInEnds: "made up" }) } }));
    expect(await row("Codex").findByText("Ready")).toBeTruthy();
    expect(row("Codex").queryByRole("button", { name: "Show me how" })).toBeNull();
  });

  it("says why a picked program was refused", async () => {
    const agents = makeAgents({ codex: { state: { status: "not_found" } } });
    const refused = { code: "INVALID_PARAMS", message: "That isn't Codex." };
    vi.mocked(agents.pickProgram).mockRejectedValue(refused);
    show(agents);
    fireEvent.click(await row("Codex").findByRole("button", { name: "Choose the Codex program…" }));
    expect((await screen.findByRole("alert")).textContent).toContain("That isn't Codex.");
  });

  it("doesn't fill the API form from an agent's choice", async () => {
    show(makeAgents(), { ...NOTHING_SAVED, configured: true, cli: "codex", model: "made-up" });
    fireEvent.click(screen.getByRole("button", { name: /API key or a local model/ }));
    const field = await screen.findByLabelText("Model", { exact: true });
    expect(field.getAttribute("value")).toBe("");
  });

  it("says when a choice wasn't saved", async () => {
    const agents = makeAgents();
    vi.mocked(agents.choose).mockRejectedValue({ code: "INTERNAL", message: "disk is full" });
    show(agents);
    await row("Codex").findByText("Ready");
    fireEvent.click(radio("Codex"));
    expect((await screen.findByRole("alert")).textContent).toContain("disk is full");
  });

  it("drops an answer to a check that a newer one has replaced", async () => {
    const slow = held<CliAgent>();
    const first = makeAgents();
    const check = vi.mocked(first.check).getMockImplementation();
    vi.mocked(first.check).mockImplementation((kind) =>
      kind === "codex" ? slow.promise : (check?.(kind) ?? new Promise(() => {})),
    );
    const { askAgain } = show(first);
    askAgain(makeAgents());
    await row("Codex").findByText("Ready");

    slow.give(codex({ status: "signed_out" }));
    await new Promise((done) => setTimeout(done, 0));
    expect(codexSays()).toContain("Ready");
  });

  it("drops what a picked program gave once a newer check has answered", async () => {
    const picked = held<CliAgent | null>();
    const first = makeAgents({ codex: { state: { status: "not_found" } } });
    vi.mocked(first.pickProgram).mockReturnValue(picked.promise);
    const { askAgain } = show(first);
    const choose = await row("Codex").findByRole("button", { name: "Choose the Codex program…" });
    fireEvent.click(choose);
    expect(choose.getAttribute("aria-busy")).toBe("true");
    askAgain(makeAgents());
    await row("Codex").findByText("Ready");

    picked.give(codex({ status: "signed_out" }));
    await new Promise((done) => setTimeout(done, 0));
    expect(codexSays()).toContain("Ready");
  });

  it("keeps Check again and its focus while checking, then moves to the row", async () => {
    const agents = makeAgents({ codex: { state: { status: "signed_out" } } });
    show(agents);
    const again = await row("Codex").findByRole("button", { name: "Check Codex again" });
    const said = output();
    const answer = held<CliAgent>();
    vi.mocked(agents.check).mockReturnValue(answer.promise);

    again.focus();
    fireEvent.click(again);
    expect(said?.textContent).toContain("Checking…");
    expect(again.getAttribute("aria-busy")).toBe("true");
    expect(document.activeElement).toBe(again);

    answer.give(codex(ready()));
    await waitFor(() => expect(said?.textContent).toContain("Ready"));
    expect(document.activeElement).toBe(screen.getByRole("group", { name: "Codex" }));
  });

  it("says when an agent couldn't be checked, and checks it again", async () => {
    const agents = makeAgents();
    const check = vi.mocked(agents.check).getMockImplementation();
    vi.mocked(agents.check).mockImplementation((kind) =>
      kind === "codex"
        ? Promise.reject({ code: "INTERNAL", message: "no answer in time" })
        : (check?.(kind) ?? new Promise(() => {})),
    );
    show(agents);
    expect(await row("Codex").findByText("Couldn't check")).toBeTruthy();
    expect(row("Codex").getByText("no answer in time")).toBeTruthy();

    vi.mocked(agents.check).mockImplementation(check ?? (() => new Promise(() => {})));
    fireEvent.click(row("Codex").getByRole("button", { name: "Check Codex again" }));
    expect(await row("Codex").findByText("Ready")).toBeTruthy();
  });

  it("saves no model when Default model is picked", async () => {
    const agents = makeAgents({ codex: { models: [model("made-a", "Made A")] } });
    show(agents, { ...NOTHING_SAVED, configured: true, cli: "codex", model: "made-a" });
    await pickModel("Codex", "Default model");
    await waitFor(() => expect(agents.choose).toHaveBeenCalledWith("codex", null, null));
  });

  it("still shows a saved model that is no longer listed", async () => {
    const agents = makeAgents({ codex: { models: [model("made-a", "Made A", true)] } });
    show(agents, { ...NOTHING_SAVED, configured: true, cli: "codex", model: "made-gone" });
    const menu = await row("Codex").findByRole("combobox");
    expect(menu.textContent).toContain("made-gone");
    fireEvent.click(menu);
    expect(await screen.findByRole("option", { name: "made-gone" })).toBeTruthy();
  });

  it("clears the last failure when something else is chosen", async () => {
    const agents = makeAgents();
    vi.mocked(agents.choose).mockRejectedValueOnce({ code: "INTERNAL", message: "disk is full" });
    show(agents);
    await row("Codex").findByText("Ready");
    fireEvent.click(radio("Codex"));
    await screen.findByRole("alert");

    fireEvent.click(radio("Claude Code"));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("clears the last failure when a program is chosen", async () => {
    const agents = makeAgents({ codex: { state: { status: "not_found" } } });
    vi.mocked(agents.choose).mockRejectedValueOnce({ code: "INTERNAL", message: "disk is full" });
    show(agents);
    await row("Claude Code").findByText("Ready");
    fireEvent.click(radio("Claude Code"));
    await screen.findByRole("alert");

    fireEvent.click(await row("Codex").findByRole("button", { name: "Choose the Codex program…" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("says that it is busy while the API form saves", async () => {
    const { onBusyChange } = show(makeAgents());
    fireEvent.click(screen.getByRole("button", { name: /API key or a local model/ }));
    fireEvent.change(await screen.findByLabelText("Model", { exact: true }), {
      target: { value: "made-up" },
    });
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "made-up-key" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await waitFor(() => expect(onBusyChange).toHaveBeenLastCalledWith(true));
  });
});
