import { open } from "@tauri-apps/plugin-dialog";
import { describe, expect, it, vi } from "vitest";
import { pickRomFile } from "./openProject";

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
}));

describe("pickRomFile", () => {
  it("allows both lowercase and uppercase GBA file extensions", async () => {
    await pickRomFile();
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({
        filters: [expect.objectContaining({ extensions: expect.arrayContaining(["gba", "GBA"]) })],
      }),
    );
  });
});
