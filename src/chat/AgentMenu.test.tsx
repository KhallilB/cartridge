// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CliAgentAccess } from "../ipc/client";
import type { AgentStatus, CliAgent, CliKind, CliModel, CliState } from "../ipc/types";
import { AgentMenu, type AgentMenuProps } from "./AgentMenu";

afterEach(cleanup);

const NOTHING_SAVED: AgentStatus = {
  configured: false,
  provider: null,
  model: null,
  base_url: null,
  has_key: false,
  cli: null,
  effort: null,
};
const saved = (more: Partial<AgentStatus>): AgentStatus => ({
  ...NOTHING_SAVED,
  configured: true,
  ...more,
});

const READY: CliState = { status: "ready", billing: "sign_in", signInEnds: null };
const MODELS: CliModel[] = [
  { id: "made-large", name: "Made-up Large", isDefault: true, efforts: [], defaultEffort: null },
  {
    id: "made-small",
    name: "Made-up Small",
    isDefault: false,
    efforts: ["high"],
    defaultEffort: null,
  },
];

type Looks = Partial<Record<CliKind, { state?: CliState; models?: CliModel[] }>>;

function makeAgents(looks: Looks = {}) {
  return {
    check: vi.fn<CliAgentAccess["check"]>(async (kind) => ({
      kind,
      state: READY,
      models: MODELS,
      ...looks[kind],
    })),
    choose: vi.fn<CliAgentAccess["choose"]>(async (cli, model, effort) =>
      saved({ cli, model, effort }),
    ),
    chooseFirst: vi.fn<CliAgentAccess["chooseFirst"]>(async (cli) => saved({ cli })),
    pickProgram: vi.fn<CliAgentAccess["pickProgram"]>(async () => null),
  };
}

function show(props: Partial<AgentMenuProps> = {}) {
  const agents = makeAgents();
  const spies = { onStatus: vi.fn(), onSettings: vi.fn(), onError: vi.fn() };
  render(<AgentMenu agents={agents} status={NOTHING_SAVED} {...spies} {...props} />);
  return { agents, ...spies };
}

const trigger = (name: string) =>
  screen.findByRole("button", { name: `Change agent or model: ${name}` });
const open = async () =>
  fireEvent.click(
    screen.getByRole("button", { name: /^(Change agent or model|Set up an agent$)/ }),
  );
const item = (name: string) => screen.findByRole("menuitemradio", { name });
const names = () => screen.queryAllByRole("menuitemradio").map((found) => found.textContent);

describe("AgentMenu", () => {
  it.each<[string, AgentStatus, string]>([
    ["a picked model", saved({ cli: "codex", model: "made-small" }), "Codex · Made-up Small"],
    ["the agent's default", saved({ cli: "claude_code" }), "Claude Code · Made-up Large"],
    ["a local model", saved({ provider: "open_ai_compatible", model: "made-up" }), "made-up"],
  ])("names the agent and model in use: %s", async (_, status, name) => {
    show({ status });
    expect(await trigger(name)).toBeTruthy();
  });

  it("is named by the words it shows when nothing is set up", async () => {
    show();
    const found = await screen.findByRole("button", { name: "Set up an agent" });
    expect(found.textContent).toBe("Set up an agent");
  });

  it("asks an agent nothing until the menu opens, unless its model needs a name", async () => {
    const { agents } = show({ status: saved({ provider: "gemini", model: "made-up" }) });
    expect(agents.check).not.toHaveBeenCalled();
    await open();
    await item("Codex · Made-up Small");
    expect(agents.check.mock.calls).toEqual([["claude_code"], ["codex"]]);
  });

  it("lists the models of ready agents and marks the one in use", async () => {
    const agents = makeAgents({ claude_code: { state: { status: "signed_out" }, models: [] } });
    show({ agents, status: saved({ cli: "codex", model: "made-small" }) });
    await open();
    const used = await item("Codex · Made-up Small");
    expect(used.getAttribute("aria-checked")).toBe("true");
    expect(names()).toEqual(["Codex · Made-up Large", "Codex · Made-up Small"]);
  });

  it("switches on a pick, and does nothing for the one in use", async () => {
    const { agents, onStatus } = show({ status: saved({ cli: "claude_code" }) });
    await open();
    fireEvent.click(await item("Claude Code · Made-up Large"));
    await open();
    fireEvent.click(await item("Codex · Made-up Small"));
    await waitFor(() => expect(onStatus).toHaveBeenCalledTimes(1));
    expect(agents.choose.mock.calls).toEqual([["codex", "made-small", null]]);
    expect(onStatus).toHaveBeenCalledWith(saved({ cli: "codex", model: "made-small" }));
  });

  it("keeps the saved effort for the same agent, and none for another", async () => {
    const { agents } = show({ status: saved({ cli: "codex", effort: "high" }) });
    await open();
    fireEvent.click(await item("Codex · Made-up Small"));
    await open();
    fireEvent.click(await item("Claude Code · Made-up Small"));
    await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(2));
    expect(agents.choose.mock.calls).toEqual([
      ["codex", "made-small", "high"],
      ["claude_code", "made-small", null],
    ]);
  });

  it("says why a switch wasn't saved", async () => {
    const agents = makeAgents();
    agents.choose.mockRejectedValue({ code: "INTERNAL", message: "disk is full" });
    const { onError } = show({ agents });
    await open();
    fireEvent.click(await item("Codex · Made-up Small"));
    await waitFor(() => expect(onError).toHaveBeenCalledWith("disk is full"));
  });

  it.each([
    ["api_key", "uses an API key"],
    ["other", "uses another service"],
  ] as const)("says which agent bills elsewhere: %s", async (billing, words) => {
    const billed: CliState = { ...READY, billing };
    show({ agents: makeAgents({ claude_code: { state: billed } }) });
    await open();
    expect(await item(`Claude Code · Made-up Large · ${words}`)).toBeTruthy();
    expect(await item("Codex · Made-up Large")).toBeTruthy();
  });

  it("shows a saved model the agent no longer lists, and offers its default", async () => {
    // Codex set to a local service lists no models.
    const agents = makeAgents({ codex: { models: [] } });
    const status = saved({ cli: "codex", model: "made-gone" });
    const { onStatus } = show({ agents, status });
    await open();
    const gone = await item("Codex · made-gone · no longer listed");
    expect(gone.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(await item("Codex · Default model"));
    await waitFor(() => expect(onStatus).toHaveBeenCalled());
    expect(agents.choose).toHaveBeenCalledWith("codex", null, null);
  });

  it("leads to Agent settings", async () => {
    const { onSettings } = show();
    await open();
    fireEvent.click(await screen.findByRole("menuitem", { name: "Agent settings…" }));
    expect(onSettings).toHaveBeenCalledTimes(1);
  });

  it("switches nothing while a reply is coming", async () => {
    const { agents } = show({ busy: true });
    await open();
    const other = await item("Codex · Made-up Small");
    expect(other.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(other);
    expect(agents.choose).not.toHaveBeenCalled();
  });

  it.each<[Partial<AgentMenuProps>, string]>([
    [{ losesChat: true }, "Switching starts a new chat."],
    [{ losesChat: true, busy: true }, "You can switch once the reply ends."],
    [{ busy: true }, "You can switch once the reply ends."],
  ])("describes the menu with what a pick would do: %o", async (props, said) => {
    show(props);
    await open();
    const about = screen.getByRole("menu").getAttribute("aria-describedby");
    expect(document.getElementById(about ?? "")?.textContent).toBe(said);
  });

  const signedOut = (kind: CliKind): CliAgent => ({
    kind,
    state: { status: "signed_out" },
    models: [],
  });
  const ready = (kind: CliKind): CliAgent => ({ kind, state: READY, models: MODELS });
  const checking = () => screen.queryByText("Checking your agents…");
  const close = async () => {
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  };

  it("lists the agents once, when all of them have answered", async () => {
    const agents = makeAgents();
    let answer = (_: CliAgent) => {};
    agents.check.mockImplementation((kind) =>
      kind === "codex"
        ? new Promise((resolve) => {
            answer = resolve;
          })
        : Promise.resolve(ready(kind)),
    );
    show({ agents });
    await open();
    await act(async () => {});
    expect(checking()).toBeTruthy();
    expect(names()).toEqual([]);
    expect(screen.getByRole("menuitem", { name: "Agent settings…" })).toBeTruthy();

    await act(async () => answer(ready("codex")));
    expect(names()).toHaveLength(4);
    expect(checking()).toBeNull();
  });

  it("keeps the last list while open again, and shows news the next time", async () => {
    const agents = makeAgents();
    show({ agents, status: saved({ cli: "claude_code" }) });
    await open();
    await item("Codex · Made-up Small");
    await close();

    agents.check.mockImplementation(async (kind) => signedOut(kind));
    await open();
    expect(checking()).toBeNull();
    await act(async () => {});
    expect(names()).toHaveLength(4);
    await close();

    await open();
    await act(async () => {});
    expect(names()).toEqual([]);
  });

  it("waits for new answers when the agent in use wasn't ready in the last list", async () => {
    const agents = makeAgents();
    agents.check.mockImplementation(async (kind) => signedOut(kind));
    show({ agents, status: saved({ cli: "claude_code" }) });
    await open();
    await act(async () => {});
    expect(names()).toEqual([]);
    await close();

    agents.check.mockImplementation(async (kind) => ready(kind));
    await open();
    expect(checking()).toBeTruthy();
    await act(async () => {});
    expect(names()).toHaveLength(4);
  });

  it("ignores what an earlier opening heard", async () => {
    const agents = makeAgents();
    let answer = (_: CliAgent) => {};
    const slow = new Promise<CliAgent>((resolve) => {
      answer = resolve;
    });
    agents.check.mockImplementation(async (kind) => (kind === "codex" ? slow : signedOut(kind)));
    show({ agents });
    await open();
    await act(async () => {});
    await close();

    agents.check.mockImplementation(async (kind) => (kind === "codex" ? slow : ready(kind)));
    await open();
    await act(async () => answer(ready("codex")));
    expect(names()).toHaveLength(4);
  });

  it("lists the others when a check fails", async () => {
    const agents = makeAgents();
    agents.check.mockImplementation(async (kind) => {
      if (kind === "codex") throw { code: "INTERNAL", message: "made up" };
      return ready(kind);
    });
    show({ agents });
    await open();
    await act(async () => {});
    expect(checking()).toBeNull();
    expect(names()).toHaveLength(2);
  });

  it("keeps no list while no agent program is in use", async () => {
    const agents = makeAgents();
    show({ agents });
    await open();
    await item("Codex · Made-up Small");
    await close();

    await open();
    expect(checking()).toBeTruthy();
    expect(names()).toEqual([]);
  });
});
