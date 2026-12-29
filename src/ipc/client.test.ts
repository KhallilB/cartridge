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

  it("looks at and chooses agent programs by the desktop's own names", async () => {
    const status = { configured: true, has_key: false, cli: "codex" };
    const invoke = vi.fn(
      async (command: string, _args: unknown): Promise<unknown> =>
        command === "agent_cli_check"
          ? { kind: "codex", state: { status: "not_found" }, models: [] }
          : status,
    );
    const client = createTauriStudioClient({ invoke, listen: async () => () => {} } as never);

    await client.cliAgents?.check("codex");
    await client.cliAgents?.choose("codex", null);

    expect(invoke.mock.calls).toEqual([
      ["agent_cli_check", { kind: "codex" }],
      ["agent_choose_cli", { kind: "codex", model: null }],
    ]);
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
