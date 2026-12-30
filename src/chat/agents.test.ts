import { describe, expect, it } from "vitest";
import type { AgentStatus } from "../ipc/types";
import { agentLabel } from "./agents";

const STATUS: AgentStatus = {
  configured: true,
  provider: null,
  model: null,
  base_url: null,
  has_key: false,
  cli: null,
};
describe("agentLabel", () => {
  it.each<[Partial<AgentStatus>, string | null]>([
    [{ cli: "claude_code" }, "Claude Code"],
    [{ cli: "codex", model: "made-up" }, "Codex · made-up"],
    [{ model: "made-up" }, "made-up"],
    [{ configured: false }, null],
  ])("names what the chat uses (%o)", (saved, label) => {
    expect(agentLabel({ ...STATUS, ...saved })).toBe(label);
  });
});
