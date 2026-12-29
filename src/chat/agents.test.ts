import { describe, expect, it, vi } from "vitest";
import type { CliAgentAccess } from "../ipc/client";
import type { AgentStatus, CliAgent } from "../ipc/types";
import { agentLabel, shareChecks } from "./agents";

const STATUS: AgentStatus = {
  configured: true,
  provider: null,
  model: null,
  base_url: null,
  has_key: false,
  cli: null,
  effort: null,
};
const found: CliAgent = { kind: "codex", state: { status: "not_found" }, models: [] };

function makeAgents() {
  return {
    check: vi.fn<CliAgentAccess["check"]>(async () => found),
    choose: vi.fn<CliAgentAccess["choose"]>(async () => STATUS),
    chooseFirst: vi.fn<CliAgentAccess["chooseFirst"]>(async () => STATUS),
    pickProgram: vi.fn<CliAgentAccess["pickProgram"]>(async () => null),
  };
}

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

describe("shareChecks", () => {
  it("saves the agent, model and effort as they were picked", async () => {
    const agents = makeAgents();
    await shareChecks(agents).choose("codex", "made-up", "high");
    expect(agents.choose.mock.calls).toEqual([["codex", "made-up", "high"]]);
  });

  it("asks again once a check has ended, failed or not", async () => {
    const agents = makeAgents();
    agents.check.mockRejectedValueOnce(new Error("made up"));
    const shared = shareChecks(agents);
    await expect(shared.check("codex")).rejects.toThrow("made up");
    await shared.check("codex");
    await shared.check("codex");
    expect(agents.check).toHaveBeenCalledTimes(3);
  });

  it("asks again for an agent whose program was picked, which ends the older check", async () => {
    const agents = makeAgents();
    agents.check.mockImplementation(() => new Promise(() => {}));
    const shared = shareChecks(agents);
    void shared.check("codex");
    void shared.check("codex");
    expect(agents.check).toHaveBeenCalledTimes(1);
    await shared.pickProgram("codex");
    void shared.check("codex");
    expect(agents.check).toHaveBeenCalledTimes(2);
  });

  it("keeps sharing the newer check when an older one ends after a pick", async () => {
    const agents = makeAgents();
    const answers: ((found: CliAgent) => void)[] = [];
    agents.check.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
    const shared = shareChecks(agents);
    const older = shared.check("codex");
    await shared.pickProgram("codex");
    void shared.check("codex");
    answers[0]?.(found);
    await older;
    void shared.check("codex");
    expect(agents.check).toHaveBeenCalledTimes(2);
  });

  it("drops an answer it was keeping when a program is picked", async () => {
    const agents = makeAgents();
    const shared = shareChecks(agents);
    shared.answerNext(found);
    await shared.pickProgram("codex");
    await shared.check("codex");
    expect(agents.check).toHaveBeenCalledTimes(1);
  });

  it("tells what a picked program answered, until told to stop", async () => {
    const agents = makeAgents();
    agents.pickProgram.mockResolvedValue(found);
    const shared = shareChecks(agents);
    const hear = vi.fn();
    const stop = shared.onAnswer(hear);
    await shared.pickProgram("codex");
    expect(hear.mock.calls).toEqual([[found, 1]]);

    stop();
    await shared.pickProgram("codex");
    await shared.check("codex");
    expect(hear).toHaveBeenCalledTimes(1);
  });
});
