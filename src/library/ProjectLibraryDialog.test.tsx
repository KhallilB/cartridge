// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { ProjectLibraryDialog } from "./ProjectLibraryDialog";

afterEach(cleanup);

function makeEmptyClient(): StudioClient {
  return {
    mode: "preview",
    invoke: vi.fn(async (command: string) => {
      if (command === "project_list") return { projects: [] };
      if (command === "rom_library_list") return { entries: [] };
      throw new Error(`unexpected command: ${command}`);
    }),
    subscribeStudioEvents: vi.fn(() => () => {}),
  } as unknown as StudioClient;
}

describe("ProjectLibraryDialog", () => {
  it("closes the library dialog before opening MCP setup", async () => {
    const order: string[] = [];
    const onClose = vi.fn(() => order.push("close"));
    const onOpenMcp = vi.fn(() => order.push("openMcp"));

    render(
      <ProjectLibraryDialog
        open
        onClose={onClose}
        client={makeEmptyClient()}
        onOpened={vi.fn()}
        onOpenMcp={onOpenMcp}
      />,
    );

    const mcpButton = await screen.findByRole("button", { name: /Connect MCP/i });
    fireEvent.click(mcpButton);

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onOpenMcp).toHaveBeenCalledTimes(1);
    expect(order).toEqual(["close", "openMcp"]);
  });
});
