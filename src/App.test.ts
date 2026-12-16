import { describe, expect, it } from "vitest";
import { APP_TITLE } from "./App";

describe("App shell", () => {
  it("exports the workbench title", () => {
    expect(APP_TITLE).toBe("Cartridge");
  });
});
