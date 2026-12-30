import { describe, expect, it, vi } from "vitest";
import { createPreviewStudioClient, createTauriStudioClient } from "./client";

describe("createTauriStudioClient", () => {
  it("stops the agent through the desktop's cancel command, and passes on its failure", async () => {
    const invoke = vi.fn(async (_command: string): Promise<unknown> => null);
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);

    await client.mcp?.cancelInFlight?.();
    expect(invoke.mock.calls.map(([command]) => command)).toEqual(["mcp_cancel"]);

    invoke.mockRejectedValueOnce({ code: "INTERNAL", message: "server is down" });
    await expect(client.mcp?.cancelInFlight?.()).rejects.toMatchObject({
      message: "server is down",
    });
  });

  it("reads and connects outside agents by the desktop's own names", async () => {
    const found = { id: "agy", installed: true, registration: "current" };
    const replies: Record<string, unknown> = {
      mcp_connection: { url: "u", manifest_path: "/made-up/m.json", shim_path: "/made-up/shim" },
      mcp_outside_agents: [found],
      mcp_connect_agent: found,
    };
    const invoke = vi.fn(async (command: string, _args: unknown) => replies[command]);
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);

    expect(await client.mcp?.connection()).toEqual({
      url: "u",
      manifestPath: "/made-up/m.json",
      shimPath: "/made-up/shim",
    });
    expect(await client.mcp?.outsideAgents()).toEqual([found]);
    expect(await client.mcp?.connectAgent("agy")).toEqual(found);
    expect(invoke.mock.calls.map(([command, args]) => [command, args])).toEqual([
      ["mcp_connection", undefined],
      ["mcp_outside_agents", undefined],
      ["mcp_connect_agent", { agent: "agy" }],
    ]);
  });

  it("looks at, chooses and locates agent programs by the desktop's own names", async () => {
    const status = { configured: true, has_key: false, cli: "codex" };
    const found = { kind: "claude_code", state: { status: "not_found" }, models: [] };
    const invoke = vi.fn(
      async (command: string, _args: unknown): Promise<unknown> =>
        command === "agent_cli_check" ? found : command.startsWith("agent_choose") ? status : null,
    );
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);

    await client.cliAgents?.check("codex");
    await client.cliAgents?.choose("codex", null, "high");
    await client.cliAgents?.chooseFirst("codex");
    // Only the desktop names the file: the window sends no path.
    expect(await client.cliAgents?.pickProgram("claude_code")).toBeNull();
    invoke.mockResolvedValueOnce(found);
    expect(await client.cliAgents?.pickProgram("claude_code")).toEqual(found);

    expect(invoke.mock.calls).toEqual([
      ["agent_cli_check", { kind: "codex" }],
      ["agent_choose_cli", { kind: "codex", model: null, effort: "high" }],
      ["agent_choose_first_cli", { kind: "codex" }],
      ["agent_pick_program", { kind: "claude_code" }],
      ["agent_pick_program", { kind: "claude_code" }],
    ]);
  });

  it("lists an API provider's models by the desktop's own names, and refuses another shape", async () => {
    const model = {
      id: "made-up-one",
      name: "Made Up One",
      is_default: false,
      efforts: [],
      default_effort: null,
    };
    const invoke = vi.fn(
      async (_command: string, _args: unknown): Promise<unknown> => ({
        models: [model],
        partial: true,
      }),
    );
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);
    const input = { provider: "open_ai" as const, model: "", base_url: null, api_key: null };

    expect(await client.agent?.listModels(input)).toEqual({
      models: [
        {
          id: "made-up-one",
          name: "Made Up One",
          isDefault: false,
          efforts: [],
          defaultEffort: null,
        },
      ],
      partial: true,
    });
    expect(invoke.mock.calls).toEqual([["agent_list_models", { input }]]);
    for (const reply of [[model], { models: [model] }, { models: ["made-up"], partial: false }]) {
      invoke.mockResolvedValueOnce(reply);
      await expect(client.agent?.listModels(input)).rejects.toMatchObject({
        code: "INVALID_RESPONSE",
      });
    }
  });

  it("reads an agent's plan, and calls whatever goes wrong not available", async () => {
    const invoke = vi.fn(
      async (_command: string, _args: unknown): Promise<unknown> => ({ status: "no_plan_limit" }),
    );
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);
    const notAvailable = { status: "not_available" };

    expect(await client.cliAgents?.planUsage?.("codex")).toEqual({ status: "no_plan_limit" });
    expect(invoke.mock.calls).toEqual([["agent_plan_usage", { kind: "codex" }]]);
    invoke.mockResolvedValueOnce({ status: "made_up" });
    expect(await client.cliAgents?.planUsage?.("codex")).toEqual(notAvailable);
    invoke.mockRejectedValueOnce({ code: "INTERNAL", message: "made up" });
    expect(await client.cliAgents?.planUsage?.("codex")).toEqual(notAvailable);
  });

  it("asks for pictures by the desktop's own names, and refuses a reply that isn't bytes", async () => {
    const reply = new ArrayBuffer(4);
    const invoke = vi.fn(async (_command: string, _args: unknown): Promise<unknown> => reply);
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);
    const input = { projectId: "p1", rev: 2, set: "people", ids: [3] };

    expect(await client.pictures?.(input)).toBe(reply);
    expect(invoke.mock.calls).toEqual([["rom_pictures", input]]);
    invoke.mockResolvedValueOnce([0, 0, 0, 0]);
    await expect(client.pictures?.(input)).rejects.toMatchObject({ code: "INVALID_RESPONSE" });
  });
});

it("names the values in several of the preview's records, as the desktop does", async () => {
  const preview = createPreviewStudioClient();
  const ids = { schema_id: "patrols", entity_ids: ["tollgate"], rev: 0 };
  const { names } = (await preview.invokeCommand("entity_get_batch", ids)) as { names: unknown[] };
  expect(names).toEqual([expect.objectContaining({ rank: "Captain" })]);
});
