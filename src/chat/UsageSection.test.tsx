// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentAccess, CliAgentAccess, StudioClient } from "../ipc/client";
import type {
  AgentStatus,
  AgentTurnReply,
  CliKind,
  CliModel,
  PlanLimit,
  PlanUsage,
  StudioEvent,
} from "../ipc/types";
import { AgentChatPane, type AgentChatPaneProps } from "./AgentChatPane";
import { shareChecks } from "./agents";
import { createDraftStore } from "./draft";

// A Monday morning.
const NOW = Date.parse("2001-02-05T09:00:00Z");
const at = (iso: string) => Date.parse(iso) / 1000;

beforeEach(() => {
  vi.stubEnv("TZ", "UTC");
  vi.useFakeTimers({ shouldAdvanceTime: true, now: NOW });
  Element.prototype.scrollIntoView = () => {};
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

const FIVE_HOUR: PlanLimit = {
  minutes: 300,
  model: null,
  usedPercent: 42,
  resetsAt: at("2001-02-05T15:40:00Z"),
};
const WEEKLY: PlanLimit = {
  minutes: 10_080,
  model: null,
  usedPercent: 18,
  resetsAt: at("2001-02-09T00:00:00Z"),
};
const limits = (...all: PlanLimit[]): PlanUsage => ({ status: "limits", limits: all });
const used = (limit: PlanLimit, usedPercent: number): PlanLimit => ({ ...limit, usedPercent });

const saved = (cli: CliKind | null, more: Partial<AgentStatus> = {}): AgentStatus => ({
  configured: true,
  provider: null,
  model: null,
  base_url: null,
  has_key: false,
  cli,
  effort: null,
  ...more,
});

const MODELS: CliModel[] = [
  { id: "made-large", name: "Made-up Large", isDefault: true, efforts: [], defaultEffort: null },
  { id: "made-small", name: "Made-up Small", isDefault: false, efforts: [], defaultEffort: null },
];

/** Plan reads that answer when the test says so. */
function held() {
  const out: { kind: CliKind; answer: (found: PlanUsage) => Promise<void> }[] = [];
  const planUsage = vi.fn(
    (kind: CliKind) =>
      new Promise<PlanUsage>((resolve) => {
        out.push({ kind, answer: async (found) => act(async () => resolve(found)) });
      }),
  );
  const answer = (found: PlanUsage, read = out.length - 1) => {
    const asked = out[read];
    if (!asked) throw new Error("No plan was asked for");
    return asked.answer(found);
  };
  return { planUsage, answer };
}

type Props = Partial<AgentChatPaneProps> & {
  readonly invoke?: StudioClient["invokeCommand"];
  readonly planUsage?: CliAgentAccess["planUsage"];
  readonly send?: AgentAccess["sendMessage"];
};

/** Keeps what is saved, as the app does. */
function show({ invoke, planUsage, send, agentStatus = saved("codex"), ...props }: Props = {}) {
  const cliAgents = shareChecks({
    check: async (kind) => ({
      kind,
      state: { status: "ready", billing: "sign_in", signInEnds: null },
      models: MODELS,
    }),
    choose: async (cli, model, effort) => saved(cli, { model, effort }),
    chooseFirst: async (cli) => saved(cli),
    pickProgram: async () => null,
    planUsage,
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: invoke ?? vi.fn(async () => ({ rev: 1 })),
    subscribeStudioEvents: () => () => {},
    agent: {
      configure: async () => saved(null),
      status: async () => saved(null),
      testConnection: async () => ({ ok: true, provider: "anthropic", model: "made-up" }),
      sendMessage: send ?? (async () => ({ turn_id: "t1", content: "Done", tool_calls: 0 })),
      cancelTurn: async () => true,
      newChat: async () => {},
      findLocalModels: async () => [],
      listModels: async () => ({ models: [], partial: false }),
    },
  };
  let now: Partial<AgentChatPaneProps> = props;
  function Kept({ more }: { readonly more: Partial<AgentChatPaneProps> }) {
    const [status, setStatus] = useState(agentStatus);
    return (
      <AgentChatPane
        client={client}
        projectId="proj-1"
        headRev={1}
        activity={[]}
        proposals={[]}
        agentStatus={status}
        onAgentStatus={setStatus}
        cliAgents={cliAgents}
        {...more}
      />
    );
  }
  const view = render(<Kept more={now} />);
  const change = (more: Partial<AgentChatPaneProps>) => {
    now = { ...now, ...more };
    view.rerender(<Kept more={now} />);
  };
  return { change, unmount: view.unmount };
}

const picker = () => screen.getByRole("dialog", { name: "Agent, model and effort" });
const open = async () => {
  fireEvent.click(screen.getByRole("button", { name: /^Change agent or model/ }));
  await act(async () => {});
};
const close = async () => {
  fireEvent.keyDown(picker(), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
};
/** A time is written with more than one kind of space. */
const plain = (text: string | null | undefined) => text?.replace(/\s/g, " ");
const usage = () => plain(within(picker()).queryByRole("region", { name: "Usage" })?.textContent);
const bars = () =>
  within(picker())
    .queryAllByRole("progressbar")
    .map((bar) => [
      document.getElementById(bar.getAttribute("aria-labelledby") ?? "")?.textContent,
      plain(bar.getAttribute("aria-valuetext")),
    ]);

async function say(text = "Made up") {
  fireEvent.change(screen.getByLabelText("Message"), { target: { value: text } });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
  });
}
/** Answers each message with the next of these. */
function replies(...each: AgentTurnReply["usage"][]): AgentAccess["sendMessage"] {
  return async () => ({ turn_id: "t1", content: "Done", tool_calls: 0, usage: each.shift() });
}
const held54k = (window: number | null, held = 54_000) => ({
  limits: [],
  tokens: { used: held, window },
});
const event = (seq: number, kind: string, payload: unknown = {}): StudioEvent => ({
  seq,
  project_id: "proj-1",
  kind,
  payload,
  timestamp_ms: seq,
});

/** How far along the only bar is. */
const filled = () => within(picker()).getByRole("progressbar").getAttribute("aria-valuenow");

describe("this chat in the picker", () => {
  it("says how full it is from the newest reply, and nothing before one", async () => {
    const unsaid = { limits: [], tokens: null };
    show({ send: replies(held54k(200_000), unsaid, held54k(200_000, 208_000)) });
    await open();
    expect(usage()).not.toContain("This chat");
    await close();

    await say();
    await open();
    const full = ["This chat", "27% full · 54,000 of 200,000 tokens"];
    expect(bars()).toEqual([full]);
    await close();

    // A reply that says nothing of its size leaves the last one.
    await say();
    await open();
    expect(bars()).toEqual([full]);
    await close();

    await say();
    await open();
    expect(bars()).toEqual([["This chat", "104% full · 208,000 of 200,000 tokens"]]);
    expect(filled()).toBe("100");
  });

  it("counts the tokens alone once a reply no longer knows the model's size", async () => {
    show({ send: replies(held54k(200_000), held54k(null, 60_000)) });
    await say();
    await open();
    expect(filled()).toBe("27");
    await close();

    await say();
    await open();
    expect(usage()).toContain("This chat 60,000 tokens used");
    expect(usage()).not.toContain("%");
    expect(bars()).toEqual([]);
  });

  it.each<[string, AgentStatus]>([
    ["a model of unknown size", saved("codex")],
    ["an API key", saved(null, { provider: "anthropic", model: "made-up", has_key: true })],
  ])("counts the tokens with no bar for %s", async (_, agentStatus) => {
    const reads = held();
    show({ agentStatus, planUsage: reads.planUsage, send: replies(held54k(null)) });
    await say();
    await open();
    expect(usage()).toContain("This chat 54,000 tokens used");
    expect(bars()).toEqual([]);
    expect(reads.planUsage).toHaveBeenCalledTimes(agentStatus.cli ? 1 : 0);
  });

  it.each<[string, StudioEvent, boolean]>([
    ["a new chat", event(2, "agent.chat_cleared"), false],
    ["a chat that ended", event(2, "agent.error", { chat_ended: true }), false],
    ["a failure the chat survives", event(2, "agent.error", { chat_ended: false }), true],
  ])("forgets its size only when the chat is gone: %s", async (_, next, kept) => {
    const { change } = show({ send: replies(held54k(200_000)) });
    await say();
    change({ activity: [next] });
    await open();
    expect(bars()).toHaveLength(kept ? 1 : 0);
  });
});

describe("after a message", () => {
  it("puts what the reply says over the plan read", async () => {
    const reads = held();
    const none = { limits: [], tokens: null };
    const named = { limits: [used(FIVE_HOUR, 85)], tokens: null };
    show({ planUsage: reads.planUsage, send: replies(named, none) });
    await open();
    await reads.answer(limits(FIVE_HOUR, WEEKLY));
    await close();
    await say();
    await say();
    expect(reads.planUsage).toHaveBeenCalledTimes(1);
    await open();
    expect(bars()).toEqual([
      ["5-hour limit", "85% used · Resets at 3:40 PM"],
      ["Weekly limit", "18% used · Resets Friday"],
    ]);
  });

  it.each<[string, string, CliKind | null, number]>([
    ["failed", "INTERNAL", "codex", 1],
    ["was stopped", "TURN_CANCELLED", "codex", 1],
    ["failed with an API key", "INTERNAL", null, 0],
  ])("reads the plan again when one %s", async (_, code, cli, times) => {
    const reads = held();
    const send = async () => Promise.reject({ code, message: "made up" });
    show({ planUsage: reads.planUsage, agentStatus: saved(cli), send });
    await say();
    expect(reads.planUsage.mock.calls).toEqual(times ? [["codex"]] : []);
  });
});

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const HOUR = 3_600_000;

describe("a reset time that passes", () => {
  const next: PlanLimit = { ...FIVE_HOUR, usedPercent: 0, resetsAt: at("2001-02-05T20:40:00Z") };

  it("drops the old percent and asks again, in the same row", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await open();
    await reads.answer(limits(FIVE_HOUR, WEEKLY));
    await wait(6 * HOUR);
    expect(reads.planUsage).toHaveBeenCalledTimes(1);

    await wait(HOUR);
    expect(reads.planUsage).toHaveBeenCalledTimes(2);
    expect(bars()).toEqual([
      ["5-hour limit", "Has reset"],
      ["Weekly limit", "18% used · Resets Friday"],
    ]);
    const [first] = within(picker()).getAllByRole("progressbar");
    expect(first?.getAttribute("aria-valuenow")).toBe("0");
    await reads.answer(limits(next, WEEKLY));
    expect(bars()[0]).toEqual(["5-hour limit", "0% used · Resets at 8:40 PM"]);
  });

  /** A moment at a time, as one long step hides a loop. */
  const steps = async (times = 20) => {
    for (let i = 0; i < times; i++) await wait(500);
  };
  /** Takes a second to answer, so that a loop is slow enough to count. */
  const slow = (found: () => PlanUsage) =>
    vi.fn(async () => {
      await new Promise((resolve) => setTimeout(resolve, 1000));
      return found();
    });

  it("asks once more about one already past, and not over and over", async () => {
    // Moves with each read, as when this computer's clock is hours ahead.
    const planUsage = slow(() =>
      limits({ ...FIVE_HOUR, resetsAt: Math.floor(Date.now() / 1000) - 3600 }),
    );
    show({ planUsage });
    await open();
    await steps();
    await close();
    await steps();
    expect(planUsage).toHaveBeenCalledTimes(2);

    // Opening still reads.
    await open();
    await steps();
    expect(planUsage).toHaveBeenCalledTimes(4);
  });

  it("asks once for two that are past at the same time", async () => {
    const planUsage = slow(() =>
      limits(
        { ...FIVE_HOUR, resetsAt: at("2001-02-05T08:00:00Z") },
        { ...WEEKLY, resetsAt: at("2001-02-05T07:00:00Z") },
      ),
    );
    show({ planUsage });
    await open();
    await steps();
    expect(planUsage).toHaveBeenCalledTimes(2);
  });
});

/** The notice beside the message box, as seen. */
const notice = () => plain(document.querySelector(".crt-chat-foot .crt-slim-alert p")?.textContent);
/** What screen readers were told about a limit. */
const announced = () =>
  screen
    .queryAllByRole("status")
    .map((region) => plain(region.textContent))
    .filter((text) => text?.includes("limit"));
const NEAR = used(FIVE_HOUR, 85);
const SAID = "85% of your 5-hour limit is used. It resets at 3:40 PM.";

/** Reads the plan through the picker and shuts it again. */
async function readAs(reads: ReturnType<typeof held>, found: PlanUsage) {
  await open();
  await reads.answer(found);
  await close();
}

describe("the notice near a limit", () => {
  it.each<[string, PlanLimit[], string | undefined]>([
    ["under 80%", [used(FIVE_HOUR, 79)], undefined],
    ["at 80%", [used(FIVE_HOUR, 80)], "80% of your 5-hour limit is used. It resets at 3:40 PM."],
    [
      "the most used of several",
      [used(FIVE_HOUR, 82), { ...WEEKLY, model: "Made Up", usedPercent: 91 }],
      "91% of your weekly limit for Made Up is used. It resets Friday.",
    ],
    [
      "all used",
      [used(FIVE_HOUR, 104)],
      "You've used all of your 5-hour limit. It resets at 3:40 PM.",
    ],
    ["no reset time", [{ ...NEAR, resetsAt: null }], "85% of your 5-hour limit is used."],
    ["a reset time passed", [{ ...NEAR, resetsAt: at("2001-02-05T08:00:00Z") }], undefined],
  ])("says so: %s", async (_, all, said) => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    expect(notice()).toBeUndefined();
    await readAs(reads, limits(...all));
    expect(notice()).toBe(said);
    expect(announced()).toEqual(said ? [said] : []);
    expect(screen.queryByRole("alert")).toBeNull();
    // A warning, never drawn as an error.
    const tone = document
      .querySelector(".crt-chat-foot .crt-slim-alert")
      ?.getAttribute("data-tone");
    expect(tone).toBe(said ? "warning" : undefined);
  });

  it("announces it once as it appears, and again only when it is all used", async () => {
    const told = [85, 86, 100].map((percent) => ({
      limits: [used(FIVE_HOUR, percent)],
      tokens: null,
    }));
    show({ send: replies(...told) });
    await say();
    expect(announced()).toEqual([SAID]);
    await say();
    expect(notice()).toContain("86%");
    expect(announced()).toEqual([SAID]);
    await say();
    expect(announced()).toEqual(["You've used all of your 5-hour limit. It resets at 3:40 PM."]);
  });

  it("stays while a later read fails, and goes when the limit resets", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await readAs(reads, limits(NEAR));
    await readAs(reads, { status: "not_available" });
    expect(notice()).toBe(SAID);
    await wait(7 * HOUR);
    expect(notice()).toBeUndefined();
    expect(announced()).toEqual([]);
  });

  it("goes when an agent without a limit is put in use", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await readAs(reads, limits(NEAR));
    await open();
    fireEvent.click(within(picker()).getByRole("radio", { name: "Claude Code" }));
    await act(async () => {
      fireEvent.click(within(picker()).getByRole("option", { name: "Made-up Small" }));
    });
    expect(notice()).toBeUndefined();
  });

  it("goes when a read finds that the account has no plan limit", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await readAs(reads, limits(NEAR));
    await readAs(reads, { status: "no_plan_limit" });
    expect(notice()).toBeUndefined();
  });

  it("counts a late reply for the agent that was asked, not the one in use by then", async () => {
    let end = (_: AgentTurnReply) => {};
    const send = () =>
      new Promise<AgentTurnReply>((resolve) => {
        end = resolve;
      });
    const { change } = show({ send, agentStatus: saved("claude_code") });
    await say();
    change({ agentStatus: saved("codex") });
    const usage = { limits: [NEAR], tokens: null };
    await act(async () => end({ turn_id: "t1", content: "Done", tool_calls: 0, usage }));
    expect(notice()).toBeUndefined();
    change({ agentStatus: saved("claude_code") });
    expect(notice()).toBe(SAID);
  });

  it("says nothing about a full chat", async () => {
    show({ send: replies(held54k(200_000, 199_000)) });
    await say();
    expect(notice()).toBeUndefined();
  });
});

it("reads nothing for a message stopped before it was sent", async () => {
  const message = createDraftStore();
  const spot = { mapId: "made-up", mapName: "Made-up Map", at: { x: 1, y: 1 } };
  const point = { ...spot, n: 1, name: null, record: null };
  message.set({ text: "Look at \u2460", attachments: [], points: [point] });
  const reads = held();
  const send = vi.fn(replies());
  // The map that the point is on never loads.
  const invoke: StudioClient["invokeCommand"] = (name) =>
    name === "map_look" ? new Promise<never>(() => {}) : Promise.resolve({ rev: 1 });
  show({ planUsage: reads.planUsage, send, invoke, message });
  await say(message.get().text);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Stop (Esc)" }));
  });
  expect(send).not.toHaveBeenCalled();
  expect(reads.planUsage).not.toHaveBeenCalled();
});

describe("two reports that cross", () => {
  it("keeps a reply's number over a read that was asked for first", async () => {
    const reads = held();
    const named = { limits: [used(FIVE_HOUR, 85)], tokens: null };
    show({ planUsage: reads.planUsage, send: replies(named) });
    await open();
    await close();
    await say();
    await reads.answer(limits(used(FIVE_HOUR, 79)));
    await open();
    expect(bars()).toEqual([["5-hour limit", "85% used · Resets at 3:40 PM"]]);
  });

  it("keeps a read's number over a reply that heard of it earlier", async () => {
    const reads = held();
    let end = (_: AgentTurnReply) => {};
    const send = () =>
      new Promise<AgentTurnReply>((resolve) => {
        end = resolve;
      });
    show({ planUsage: reads.planUsage, send });
    await say();
    await readAs(reads, limits(used(FIVE_HOUR, 85)));
    const usage = { limits: [used(FIVE_HOUR, 60)], tokens: null };
    await act(async () => end({ turn_id: "t1", content: "Done", tool_calls: 0, usage }));
    await open();
    expect(bars()).toEqual([["5-hour limit", "85% used · Resets at 3:40 PM"]]);
  });

  it("takes a read as it is when the reply during it named no limit", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage, send: replies({ limits: [], tokens: null }) });
    await readAs(reads, limits(used(FIVE_HOUR, 95)));
    await open();
    await close();
    await say();
    await reads.answer(limits(used(FIVE_HOUR, 10)));
    await open();
    expect(bars()).toEqual([["5-hour limit", "10% used · Resets at 3:40 PM"]]);
  });
});

// Another account, or a changed plan, since the last read.
it.each<[string, PlanLimit, PlanLimit, string]>([
  [
    "less used, and no reset time yet",
    used(FIVE_HOUR, 100),
    { ...FIVE_HOUR, usedPercent: 0, resetsAt: null },
    "0% used",
  ],
  [
    "a reset that comes sooner",
    used(WEEKLY, 95),
    { ...WEEKLY, usedPercent: 10, resetsAt: at("2001-02-07T00:00:00Z") },
    "10% used · Resets Wednesday",
  ],
  [
    "less used before the same reset",
    used(WEEKLY, 95),
    used(WEEKLY, 19),
    "19% used · Resets Friday",
  ],
])("shows a later read as it is: %s", async (_, first, later, said) => {
  const reads = held();
  show({ planUsage: reads.planUsage });
  await readAs(reads, limits(first));
  await readAs(reads, limits(later));
  await open();
  expect(bars().map(([, value]) => value)).toEqual([said]);
  expect(notice()).toBeUndefined();
});

it("keeps the reset time that a reply leaves out", async () => {
  const reads = held();
  const named = { limits: [{ ...FIVE_HOUR, usedPercent: 85, resetsAt: null }], tokens: null };
  show({ planUsage: reads.planUsage, send: replies(named) });
  await readAs(reads, limits(FIVE_HOUR));
  await say();
  expect(notice()).toBe(SAID);
});

describe("a computer that slept, its timers standing still", () => {
  const focus = () => fireEvent.focus(window);
  const shownAgain = () => fireEvent(document, new Event("visibilitychange"));
  it.each<[string, (() => void)[]]>([
    ["the window gets the focus", [focus]],
    ["the window is shown again", [shownAgain]],
    ["both happen at once", [shownAgain, focus]],
  ])("sees that a limit has reset as soon as %s", async (_, signs) => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await readAs(reads, limits(NEAR));
    const wake = () =>
      act(async () => {
        for (const sign of signs) sign();
      });
    // Nothing has passed, so there is nothing to read.
    await wake();
    expect(reads.planUsage).toHaveBeenCalledTimes(1);

    vi.setSystemTime(NOW + 10 * HOUR);
    await wake();
    expect(notice()).toBeUndefined();
    expect(reads.planUsage).toHaveBeenCalledTimes(2);
  });

  it("looks at the clock within a minute with no such sign", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await readAs(reads, limits(NEAR));
    vi.setSystemTime(NOW + 10 * HOUR);
    await wait(60_000);
    expect(notice()).toBeUndefined();
    expect(reads.planUsage).toHaveBeenCalledTimes(2);
  });
});

describe("the plan in the picker", () => {
  it("reads it for the agent in use as the picker opens", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    expect(reads.planUsage).not.toHaveBeenCalled();
    await open();
    expect(reads.planUsage.mock.calls).toEqual([["codex"]]);
    expect(usage()).toContain("Checking…");

    await reads.answer(limits(FIVE_HOUR, WEEKLY));
    expect(usage()).toContain("Your Codex plan");
    expect(usage()).not.toContain("Checking…");
    expect(bars()).toEqual([
      ["5-hour limit", "42% used · Resets at 3:40 PM"],
      ["Weekly limit", "18% used · Resets Friday"],
    ]);
  });

  it("shows more than the whole as it is, with the bar full", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage, agentStatus: saved("claude_code") });
    await open();
    await reads.answer(limits({ ...FIVE_HOUR, usedPercent: 104, resetsAt: null }));
    expect(usage()).toContain("Your Claude plan");
    expect(bars()).toEqual([["5-hour limit", "104% used"]]);
    expect(within(picker()).getByRole("progressbar").getAttribute("aria-valuenow")).toBe("100");
    expect(usage()).not.toContain("Resets");
  });

  const NOT_AVAILABLE = "Your Codex planUsage isn't available right now.";
  const NO_LIMIT = "Your Codex planNo plan limits on this account.";
  it.each<[string, () => Promise<PlanUsage>, string]>([
    ["a plan with no limit", async () => ({ status: "no_plan_limit" }), NO_LIMIT],
    ["not available", async () => ({ status: "not_available" }), NOT_AVAILABLE],
    ["a read that fails", () => Promise.reject(new Error("made up")), NOT_AVAILABLE],
  ])("still lets you choose with %s", async (_, planUsage, said) => {
    show({ planUsage });
    await open();
    expect(usage()).toBe(said);
    expect(bars()).toEqual([]);
    fireEvent.click(within(picker()).getByRole("option", { name: "Made-up Small" }));
    await screen.findByRole("button", { name: "Change agent or model: Codex · Made-up Small" });
  });

  /** Whether room is held for limits still to come. jsdom lays nothing out. */
  const isRoomHeld = () =>
    picker().querySelector(".crt-usage-plan")?.hasAttribute("data-room") ?? false;

  it("holds the room when an agent not yet read is put in use while open", async () => {
    const reads = held();
    const apiKey = saved(null, { provider: "anthropic", model: "made-up", has_key: true });
    show({ planUsage: reads.planUsage, agentStatus: apiKey });
    await open();
    expect(isRoomHeld()).toBe(false);
    await act(async () => {
      fireEvent.click(within(picker()).getByRole("option", { name: "Made-up Small" }));
    });
    expect(usage()).toContain("Checking…");
    expect(isRoomHeld()).toBe(true);
    // Kept once the answer is in, so that nothing moves.
    await reads.answer(limits(FIVE_HOUR));
    expect(isRoomHeld()).toBe(true);
  });

  it("names no plan once an API key is put in use while open, and moves nothing", async () => {
    const reads = held();
    const { change } = show({ planUsage: reads.planUsage });
    await open();
    await reads.answer(limits(FIVE_HOUR));
    change({
      agentStatus: saved(null, { provider: "anthropic", model: "made-up", has_key: true }),
    });
    expect(usage()).toBe("");
    expect(isRoomHeld()).toBe(true);
  });

  it("holds the room when an agent last read as not available is put in use", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage, agentStatus: saved("claude_code") });
    const use = async (agent: string) => {
      await open();
      await act(async () => {
        fireEvent.click(within(picker()).getByRole("radio", { name: agent }));
      });
      await act(async () => {
        fireEvent.click(within(picker()).getByRole("option", { name: "Made-up Small" }));
      });
    };
    await readAs(reads, { status: "not_available" });
    // Codex has no plan limit, so nothing is held as the picker next opens.
    await use("Codex");
    await reads.answer({ status: "no_plan_limit" });
    await close();

    await use("Claude Code");
    expect(reads.planUsage.mock.calls.at(-1)).toEqual(["claude_code"]);
    expect(isRoomHeld()).toBe(true);
  });

  it("leaves no timer and starts no read once the pane is gone", async () => {
    const reads = held();
    const { unmount } = show({ planUsage: reads.planUsage });
    await readAs(reads, limits(NEAR));
    unmount();
    // Passes the reset time, with every sign that would have the clock looked at.
    vi.setSystemTime(NOW + 10 * HOUR);
    await act(async () => {
      fireEvent.focus(window);
      fireEvent(document, new Event("visibilitychange"));
    });
    await wait(60_000);
    expect(reads.planUsage).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("is about the agent in use while another one's models are looked at", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await open();
    await reads.answer(limits(FIVE_HOUR));
    fireEvent.click(within(picker()).getByRole("radio", { name: "Claude Code" }));
    expect(usage()).toContain("Your Codex plan");
    expect(reads.planUsage).toHaveBeenCalledTimes(1);
  });

  it("keeps the last numbers while it asks again, and ignores an older opening's answer", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await open();
    await close();
    await open();
    await reads.answer(limits(FIVE_HOUR), 1);
    await reads.answer({ status: "not_available" }, 0);
    expect(bars()).toEqual([["5-hour limit", "42% used · Resets at 3:40 PM"]]);
    await close();

    await open();
    expect(bars()).toEqual([["5-hour limit", "42% used · Resets at 3:40 PM"]]);
    expect(usage()).not.toContain("Checking…");
  });

  it("reads the other plan when that agent is put in use, and drops the first one's", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await open();
    fireEvent.click(within(picker()).getByRole("radio", { name: "Claude Code" }));
    await act(async () => {
      fireEvent.click(within(picker()).getByRole("option", { name: "Made-up Small" }));
    });
    expect(reads.planUsage.mock.calls).toEqual([["codex"], ["claude_code"]]);
    await reads.answer(limits(FIVE_HOUR), 0);
    expect(usage()).toContain("Your Claude plan");
    expect(usage()).toContain("Checking…");
    expect(bars()).toEqual([]);
  });

  it("changes a row's numbers where it is, and puts a new limit last", async () => {
    const reads = held();
    show({ planUsage: reads.planUsage });
    await open();
    await reads.answer(limits(FIVE_HOUR, WEEKLY));
    await close();
    await open();
    const scoped = { ...WEEKLY, model: "Made Up", usedPercent: 7 };
    await reads.answer(limits(scoped, used(WEEKLY, 19), used(FIVE_HOUR, 43)));
    expect(bars()).toEqual([
      ["5-hour limit", "43% used · Resets at 3:40 PM"],
      ["Weekly limit", "19% used · Resets Friday"],
      ["Weekly limit for Made Up", "7% used · Resets Friday"],
    ]);
  });
});
