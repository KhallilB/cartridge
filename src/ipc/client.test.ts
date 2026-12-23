import { describe, expect, it, vi } from "vitest";
import { createTauriStudioClient } from "./client";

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
