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
});
