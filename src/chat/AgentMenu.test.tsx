// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CliAgentAccess } from "../ipc/client";
import type { AgentStatus, CliAgent, CliKind, CliModel, CliState, Effort } from "../ipc/types";
import { AgentMenu, type AgentMenuProps } from "./AgentMenu";

afterEach(cleanup);

/** Rows brought into view. jsdom lays nothing out. */
let seen: (string | null)[] = [];
beforeEach(() => {
  seen = [];
  Element.prototype.scrollIntoView = function (this: Element) {
    seen.push(this.textContent);
  };
});

const NOTHING_SAVED: AgentStatus = {
  configured: false,
  provider: null,
  model: null,
  base_url: null,
  has_key: false,
  cli: null,
  effort: null,
};
const saved = (more: Partial<AgentStatus>): AgentStatus => ({
  ...NOTHING_SAVED,
  configured: true,
  ...more,
});

const READY: CliState = { status: "ready", billing: "sign_in", signInEnds: null };
const model = (id: string, name: string, more: Partial<CliModel> = {}): CliModel => ({
  id,
  name,
  isDefault: false,
  efforts: [],
  defaultEffort: null,
  ...more,
});
const MODELS: CliModel[] = [
  model("made-large", "Made-up Large", {
    isDefault: true,
    efforts: ["low", "high", "xhigh"],
    defaultEffort: "low",
  }),
  model("made-small", "Made-up Small", { efforts: ["low"] }),
];

type Looks = Partial<Record<CliKind, { state?: CliState; models?: CliModel[] }>>;

function makeAgents(looks: Looks = {}) {
  return {
    check: vi.fn<CliAgentAccess["check"]>(async (kind) => ({
      kind,
      state: READY,
      models: MODELS,
      ...looks[kind],
    })),
    choose: vi.fn<CliAgentAccess["choose"]>(async (cli, model, effort) =>
      saved({ cli, model, effort }),
    ),
    chooseFirst: vi.fn<CliAgentAccess["chooseFirst"]>(async (cli) => saved({ cli })),
    pickProgram: vi.fn<CliAgentAccess["pickProgram"]>(async () => null),
  };
}

/** Keeps what is saved, as the app does. */
function show(props: Partial<AgentMenuProps> = {}) {
  const agents = makeAgents();
  const spies = { onSettings: vi.fn(), onError: vi.fn() };
  let { status = NOTHING_SAVED, ...rest } = props;
  const menu = () => (
    <AgentMenu agents={agents} status={status} onStatus={onStatus} {...spies} {...rest} />
  );
  const onStatus = vi.fn((next: AgentStatus) => {
    status = next;
    view.rerender(menu());
  });
  const view = render(menu());
  const startReply = () => {
    rest = { ...rest, busy: true };
    view.rerender(menu());
  };
  return { agents, onStatus, startReply, ...spies };
}

const trigger = (name: string) =>
  screen.findByRole("button", { name: `Change agent or model: ${name}` });
const open = async () => {
  fireEvent.click(
    screen.getByRole("button", { name: /^(Change agent or model|Set up an agent$)/ }),
  );
  // At once, so that no check has answered yet.
  return screen.getByRole("dialog", { name: "Agent, model and effort" });
};
const close = async () => {
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
};
const browse = (name: string) =>
  fireEvent.click(
    within(screen.getByRole("radiogroup", { name: "Models from" })).getByRole("radio", { name }),
  );
const search = () => screen.getByRole("combobox", { name: "Find a model" });
const type = (text: string) => fireEvent.change(search(), { target: { value: text } });
const press = (key: string, on: Element = search()) => fireEvent.keyDown(on, { key });
const item = (name: string) => screen.findByRole("option", { name });
const names = () => screen.queryAllByRole("option").map((found) => found.textContent?.trim());
const matches = () => screen.getAllByRole("status")[0]?.textContent;
const active = () =>
  document.getElementById(search().getAttribute("aria-activedescendant") ?? "")?.textContent;
const efforts = (name: string) => screen.getByRole("radiogroup", { name: `Effort for ${name}` });
const effort = (name: string) => screen.getByRole("radio", { name });

describe("AgentMenu", () => {
  it.each<[string, AgentStatus, string]>([
    ["a picked model", saved({ cli: "codex", model: "made-small" }), "Codex · Made-up Small"],
    ["the agent's default", saved({ cli: "claude_code" }), "Claude Code · Made-up Large"],
    [
      "an effort",
      saved({ cli: "codex", model: "made-small", effort: "xhigh" }),
      "Codex · Made-up Small · X-high",
    ],
    ["a local model", saved({ provider: "open_ai_compatible", model: "made-up" }), "made-up"],
  ])("names the agent and model in use: %s", async (_, status, name) => {
    show({ status });
    expect(await trigger(name)).toBeTruthy();
  });

  it("is named by the words it shows when nothing is set up", async () => {
    show();
    const found = await screen.findByRole("button", { name: "Set up an agent" });
    expect(found.textContent).toBe("Set up an agent");
  });

  it("asks an agent nothing until it opens, unless its model needs a name", async () => {
    const { agents } = show({ status: saved({ provider: "gemini", model: "made-up" }) });
    expect(agents.check).not.toHaveBeenCalled();
    await open();
    await item("Made-up Small");
    expect(agents.check.mock.calls).toEqual([["claude_code"], ["codex"]]);
  });

  it("opens on the agent in use and marks its model", async () => {
    show({ status: saved({ cli: "codex", model: "made-small" }) });
    await open();
    expect((await item("Made-up Small")).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("listbox", { name: "Models for Codex" })).toBeTruthy();
    expect(names()).toEqual(["Made-up Large", "Made-up Small"]);
    expect(effort("Codex").getAttribute("aria-checked")).toBe("true");
  });

  it.each<[string, CliState, string]>([
    ["signed out", { status: "signed_out" }, "Sign in again"],
    ["unusable", { status: "unusable", reason: "Too old." }, "Too old."],
  ])("shows and announces why an agent has no models: %s", async (_, state, why) => {
    const agents = makeAgents({ codex: { state, models: [] } });
    show({ agents, status: saved({ cli: "claude_code" }) });
    await open();
    await item("Made-up Small");
    // Only one that was there before its words changed is read out.
    const regions = screen.getAllByRole("status");
    browse("Codex");
    expect(names()).toEqual([]);
    const announced = regions.filter((region) => region.isConnected && region.textContent);
    expect(announced.map((region) => region.textContent)).toEqual([expect.stringContaining(why)]);
    browse("Claude Code");
    expect(announced[0]?.textContent).toBe("");
    browse("Codex");
    expect(screen.getByRole("dialog").textContent).toContain(why);
    expect(screen.getByRole("dialog").textContent).toContain("Agent settings shows what to do.");
  });

  it("announces the second of two agents that are not ready for the same reason", async () => {
    const out = { state: { status: "signed_out" } as const, models: [] };
    show({ agents: makeAgents({ claude_code: out, codex: out }) });
    await open();
    const said = () => screen.getAllByRole("status").map((region) => region.textContent);
    const why = "Sign in again. Agent settings shows what to do.";
    await waitFor(() => expect(said()).toContain(`Claude Code: ${why}`));
    browse("Codex");
    expect(said()).toContain(`Codex: ${why}`);
    expect(screen.getByText(why).tagName).toBe("P");
  });

  it("chooses nothing when only another agent's models are looked at", async () => {
    const { agents } = show({ status: saved({ cli: "claude_code" }) });
    await open();
    await item("Made-up Small");
    type("small");
    browse("Codex");
    expect(agents.choose).not.toHaveBeenCalled();
    expect((search() as HTMLInputElement).value).toBe("");
    expect(names()).toHaveLength(2);
    // The one in use is Claude Code's.
    expect(screen.queryByRole("option", { selected: true })).toBeNull();
    expect(efforts("Claude Code · Made-up Large")).toBeTruthy();
  });

  it("saves a pick and stays open, and does nothing for the one in use", async () => {
    const { agents, onStatus } = show({ status: saved({ cli: "claude_code" }) });
    await open();
    fireEvent.click(await item("Made-up Large"));
    browse("Codex");
    fireEvent.click(await item("Made-up Small"));
    await waitFor(() => expect(onStatus).toHaveBeenCalledTimes(1));
    expect(agents.choose.mock.calls).toEqual([["codex", "made-small", null]]);
    expect(onStatus).toHaveBeenCalledWith(saved({ cli: "codex", model: "made-small" }));
    expect((await item("Made-up Small")).getAttribute("aria-selected")).toBe("true");
    expect(efforts("Made-up Small")).toBeTruthy();
  });

  it("says why a switch wasn't saved, and gets out of the way of it", async () => {
    const agents = makeAgents();
    agents.choose.mockRejectedValue({ code: "INTERNAL", message: "disk is full" });
    const { onError } = show({ agents });
    await open();
    fireEvent.click(await item("Made-up Small"));
    await waitFor(() => expect(onError).toHaveBeenCalledWith("disk is full"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it.each([
    ["api_key", "uses an API key"],
    ["other", "uses another service"],
  ] as const)("says which agent bills elsewhere: %s", async (billing, words) => {
    const billed: CliState = { ...READY, billing };
    show({ agents: makeAgents({ claude_code: { state: billed } }) });
    await open();
    expect(await item(`Made-up Large ${words}`)).toBeTruthy();
    browse("Codex");
    expect(await item("Made-up Large")).toBeTruthy();
  });

  it("shows a saved model the agent no longer lists, and offers its default", async () => {
    // Codex set to a local service lists no models.
    const agents = makeAgents({ codex: { models: [] } });
    const status = saved({ cli: "codex", model: "made-gone" });
    const { onStatus } = show({ agents, status });
    await open();
    const gone = await item("made-gone no longer listed");
    expect(gone.getAttribute("aria-selected")).toBe("true");
    fireEvent.click(await item("Default model"));
    await waitFor(() => expect(onStatus).toHaveBeenCalled());
    expect(agents.choose).toHaveBeenCalledWith("codex", null, null);
  });

  it("leads to Agent settings", async () => {
    const { onSettings } = show();
    await open();
    fireEvent.click(await screen.findByRole("button", { name: "Agent settings…" }));
    expect(onSettings).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("switches nothing while a reply is coming", async () => {
    const { agents } = show({ busy: true, status: saved({ cli: "codex" }) });
    await open();
    const other = await item("Made-up Small");
    expect(other.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(other);
    press("ArrowDown");
    press("Enter");
    expect(effort("High").getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(effort("High"));
    await act(async () => {});
    expect(agents.choose).not.toHaveBeenCalled();
  });

  it.each<[Partial<AgentMenuProps>, string]>([
    [{ losesChat: true }, "Changing any of these starts a new chat."],
    [{ losesChat: true, busy: true }, "You can switch once the reply ends."],
    [{ busy: true }, "You can switch once the reply ends."],
  ])("is described by what a pick would do: %o", async (props, said) => {
    show(props);
    const about = (await open()).getAttribute("aria-describedby");
    expect(document.getElementById(about ?? "")?.textContent).toBe(said);
  });

  it("starts in the search box, and gives the focus back on Escape", async () => {
    show({ status: saved({ cli: "codex" }) });
    await open();
    await waitFor(() => expect(document.activeElement).toBe(search()));
    await close();
    await waitFor(async () =>
      expect(document.activeElement).toBe(await trigger("Codex · Made-up Large")),
    );
  });

  describe("finding a model", () => {
    const many = [
      model("made-a", "Alder", { isDefault: true }),
      model("made-b", "Birch"),
      model("fir-c", "Cedar"),
      model("made-d", "Drift Birch"),
    ];
    const opened = async (used = "made-b") => {
      const agents = makeAgents({ codex: { models: many } });
      const shown = show({ agents, status: saved({ cli: "codex", model: used }) });
      await open();
      await item("Alder");
      return { ...shown, agents };
    };

    it("narrows by name or id in any case, and says how many match", async () => {
      await opened();
      type("BIRCH");
      expect(names()).toEqual(["Birch", "Drift Birch"]);
      expect(matches()).toBe("2 models match.");
      type(" Fir-");
      expect(names()).toEqual(["Cedar"]);
      expect(matches()).toBe("1 model matches.");
      type("oak");
      expect(names()).toEqual([]);
      expect(matches()).toBe("No model matches.");
      type("");
      expect(names()).toHaveLength(4);
      expect(matches()).toBe("");
    });

    it("brings the model in use into view, and starts the keyboard there", async () => {
      await opened("made-d");
      expect(seen).toEqual(["Drift Birch"]);
      expect(active()).toBe("Drift Birch");
    });

    it("keeps the row Enter would pick in view as the search changes", async () => {
      await opened("made-d");
      type("b");
      expect(active()).toBe("Birch");
      expect(seen.at(-1)).toBe("Birch");
      type("");
      expect(active()).toBe("Drift Birch");
      expect(seen.at(-1)).toBe("Drift Birch");
    });

    it("goes back to the first match when the search changes after the arrows moved", async () => {
      await opened();
      press("ArrowUp");
      press("ArrowUp");
      expect(active()).toBe("Drift Birch");
      type("b");
      expect(active()).toBe("Birch");
    });

    it("moves with the arrows and picks with Enter, from the search box or the list", async () => {
      const { agents } = await opened();
      press("ArrowDown");
      expect(active()).toBe("Cedar");
      expect(seen.at(-1)).toBe("Cedar");
      press("ArrowUp");
      press("ArrowUp");
      press("ArrowUp");
      expect(active()).toBe("Drift Birch");
      press("Enter");
      await waitFor(() => expect(agents.choose).toHaveBeenCalledWith("codex", "made-d", null));

      const list = screen.getByRole("listbox");
      expect(list.tabIndex).toBe(0);
      press("ArrowDown", list);
      expect(list.getAttribute("aria-activedescendant")).toBe(
        search().getAttribute("aria-activedescendant"),
      );
      press(" ", list);
      await waitFor(() => expect(agents.choose).toHaveBeenLastCalledWith("codex", "made-a", null));
    });

    it("types a space in the search box, and picks nothing", async () => {
      const { agents } = await opened();
      type("drift");
      // True when the browser is left to type it.
      expect(press(" ")).toBe(true);
      await act(async () => {});
      expect(agents.choose).not.toHaveBeenCalled();
    });

    it("leaves Enter and the arrows to an input method while it composes", async () => {
      const { agents } = await opened();
      type("birch");
      for (const key of ["ArrowDown", "Enter"])
        expect(fireEvent.keyDown(search(), { key, isComposing: true })).toBe(true);
      await act(async () => {});
      expect(active()).toBe("Birch");
      expect(agents.choose).not.toHaveBeenCalled();
    });

    it("puts the keyboard in the search box when a row is clicked", async () => {
      await opened();
      const agent = screen.getByRole("radio", { name: "Codex" });
      act(() => agent.focus());
      expect(document.activeElement).toBe(agent);
      // False when the browser is told not to move the focus.
      expect(fireEvent.mouseDown(await item("Cedar"))).toBe(false);
      expect(document.activeElement).toBe(search());
    });

    it("picks the first match, but not with an Enter still held from opening", async () => {
      const { agents } = await opened();
      type("drift");
      fireEvent.keyDown(search(), { key: "Enter", repeat: true });
      await act(async () => {});
      expect(agents.choose).not.toHaveBeenCalled();
      press("Enter");
      await waitFor(() => expect(agents.choose).toHaveBeenCalledWith("codex", "made-d", null));
    });
  });

  describe("effort", () => {
    it("stops saying that the effort is gone on the next one, and when opened again", async () => {
      show({ status: saved({ cli: "codex", effort: "high" }) });
      const gone = () => screen.queryByText("Effort is back to Default.");
      await open();
      fireEvent.click(await item("Made-up Small"));
      await waitFor(() => expect(gone()).toBeTruthy());
      fireEvent.click(effort("Low"));
      await waitFor(() => expect(gone()).toBeNull());

      browse("Claude Code");
      fireEvent.click(await item("Made-up Small"));
      await waitFor(() => expect(gone()).toBeTruthy());
      await close();
      await open();
      expect(gone()).toBeNull();
    });

    const levels = (name: string) =>
      within(efforts(name))
        .getAllByRole("radio")
        .map((radio) => radio.closest("label")?.textContent);

    it("offers the levels of the model in use, and names the agent's default", async () => {
      const { agents } = show({ status: saved({ cli: "codex" }) });
      await open();
      await item("Made-up Small");
      expect(levels("Made-up Large")).toEqual(["Default (low)", "Low", "High", "X-high"]);
      expect(effort("Default (low)").getAttribute("aria-checked")).toBe("true");
      fireEvent.click(effort("X-high"));
      await trigger("Codex · Made-up Large · X-high");
      fireEvent.click(effort("Default (low)"));
      await trigger("Codex · Made-up Large");
      expect(agents.choose.mock.calls).toEqual([
        ["codex", null, "xhigh"],
        ["codex", null, null],
      ]);
    });

    it("moves with the arrows, and saves only on Enter, Space or a click", async () => {
      const { agents } = show({ status: saved({ cli: "codex" }) });
      await open();
      await item("Made-up Small");
      const moveTo = async (from: string, to: string) => {
        act(() => effort(from).focus());
        press("ArrowRight", effort(from));
        await waitFor(() => expect(document.activeElement).toBe(effort(to)));
      };
      await moveTo("Default (low)", "Low");
      await moveTo("Low", "High");
      await act(async () => {});
      expect(agents.choose).not.toHaveBeenCalled();
      expect(effort("Default (low)").getAttribute("aria-checked")).toBe("true");

      fireEvent.keyDown(effort("High"), { key: "Enter", repeat: true });
      await act(async () => {});
      expect(agents.choose).not.toHaveBeenCalled();
      press("Enter", effort("High"));
      await trigger("Codex · Made-up Large · High");
      await moveTo("High", "X-high");
      press(" ", effort("X-high"));
      fireEvent.keyUp(effort("X-high"), { key: " " });
      await trigger("Codex · Made-up Large · X-high");
      expect(agents.choose).toHaveBeenCalledTimes(2);
    });

    it("names the agent too while another one's models are shown", async () => {
      show({ status: saved({ cli: "codex", model: "made-small" }) });
      await open();
      await item("Made-up Small");
      expect(efforts("Made-up Small")).toBeTruthy();
      browse("Claude Code");
      expect(efforts("Codex · Made-up Small")).toBeTruthy();
      expect(screen.getByText("Effort for Codex · Made-up Small")).toBeTruthy();
      browse("Codex");
      expect(efforts("Made-up Small")).toBeTruthy();
    });

    it("says when a model has none, and shows a saved level it no longer lists", async () => {
      const agents = makeAgents({ codex: { models: [model("made-plain", "Plain")] } });
      show({ agents, status: saved({ cli: "codex", model: "made-plain" }) });
      await open();
      expect(await screen.findByText("Plain has no effort setting.")).toBeTruthy();
      cleanup();

      show({ agents, status: saved({ cli: "codex", model: "made-plain", effort: "max" }) });
      await open();
      await item("Plain");
      expect(levels("Plain")).toEqual(["Default", "Max (no longer listed)"]);
    });

    it.each<[string, Effort, string, CliKind, Effort | null]>([
      ["the new model lists it", "low", "Codex", "codex", "low"],
      ["the new model doesn't list it", "high", "Codex", "codex", null],
      ["it was another agent's", "low", "Claude Code", "claude_code", null],
    ])("keeps the effort or says it is gone: %s", async (_, before, agent, kind, after) => {
      const { agents, onStatus } = show({ status: saved({ cli: "codex", effort: before }) });
      await open();
      browse(agent);
      fireEvent.click(await item("Made-up Small"));
      await waitFor(() => expect(onStatus).toHaveBeenCalled());
      expect(agents.choose.mock.calls).toEqual([[kind, "made-small", after]]);
      const said = screen.queryByText("Effort is back to Default.");
      expect(said !== null).toBe(after === null);
    });

    /** Picks a model that lists only Low, then an effort, before the first save ends. */
    const pickBoth = async (then: string) => {
      const agents = makeAgents();
      let end = { save: () => {}, fail: () => {} };
      agents.choose.mockImplementationOnce(
        (cli, model, effort) =>
          new Promise((resolve, reject) => {
            end = {
              save: () => resolve(saved({ cli, model, effort })),
              fail: () => reject({ code: "INTERNAL", message: "disk is full" }),
            };
          }),
      );
      const shown = show({ agents, status: saved({ cli: "codex", effort: "low" }) });
      await open();
      fireEvent.click(await item("Made-up Small"));
      fireEvent.click(effort(then));
      await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(1));
      return { ...shown, agents, end };
    };

    it("drops what waits behind a save that fails, so that the reason stays", async () => {
      const { agents, onStatus, onError, end } = await pickBoth("High");
      await act(async () => end.fail());
      expect(onError.mock.calls).toEqual([["disk is full"]]);
      expect(agents.choose).toHaveBeenCalledTimes(1);
      expect(onStatus).not.toHaveBeenCalled();

      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      await open();
      expect(effort("Low").getAttribute("aria-checked")).toBe("true");
      fireEvent.click(await item("Made-up Small"));
      await waitFor(() => expect(onStatus).toHaveBeenCalledTimes(1));
    });

    it("saves nothing that still waits when a reply starts", async () => {
      const { agents, onStatus, startReply, end } = await pickBoth("Default (low)");
      startReply();
      await act(async () => end.save());
      expect(onStatus).toHaveBeenCalledTimes(1);
      expect(agents.choose).toHaveBeenCalledTimes(1);
    });

    it("says so when the model picked just before it lacks the effort", async () => {
      const { agents, end } = await pickBoth("High");
      await act(async () => end.save());
      expect(agents.choose).toHaveBeenLastCalledWith("codex", "made-small", null);
      expect(screen.getByText("Effort is back to Default.")).toBeTruthy();
    });

    it("saves an effort for the model picked just before it", async () => {
      const { agents } = show({ status: saved({ cli: "codex" }) });
      await open();
      fireEvent.click(await item("Made-up Small"));
      fireEvent.click(effort("Low"));
      await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(2));
      expect(agents.choose).toHaveBeenLastCalledWith("codex", "made-small", "low");
    });

    it("ends on the model picked last, also when it is the one still saved", async () => {
      const { agents } = show({ status: saved({ cli: "codex", effort: "low" }) });
      await open();
      const large = await item("Made-up Large");
      fireEvent.click(await item("Made-up Small"));
      fireEvent.click(large);
      await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(2));
      expect(agents.choose).toHaveBeenLastCalledWith("codex", "made-large", "low");
    });

    it("ends on the effort picked last, also when it is the one still saved", async () => {
      const { agents } = show({ status: saved({ cli: "codex", effort: "low" }) });
      await open();
      await item("Made-up Large");
      fireEvent.click(effort("High"));
      fireEvent.click(effort("Low"));
      await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(2));
      expect(agents.choose).toHaveBeenLastCalledWith("codex", null, "low");
      expect(effort("Low").getAttribute("aria-checked")).toBe("true");
    });

    it("keeps the last effort when an earlier one ends while it waits", async () => {
      const { agents } = show({ status: saved({ cli: "codex", effort: "low" }) });
      await open();
      await item("Made-up Large");
      let end = () => {};
      agents.choose.mockImplementation(
        (cli, model, effort) =>
          new Promise((resolve) => {
            end = () => resolve(saved({ cli, model, effort }));
          }),
      );
      fireEvent.click(effort("High"));
      fireEvent.click(effort("Low"));
      await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(1));
      await act(async () => end());
      fireEvent.click(effort("High"));
      await act(async () => end());
      await act(async () => end());
      expect(agents.choose.mock.calls.map(([, , last]) => last)).toEqual(["high", "low", "high"]);
    });

    it("doesn't give another agent the effort picked for this one", async () => {
      const { agents } = show({ status: saved({ cli: "codex" }) });
      await open();
      browse("Claude Code");
      fireEvent.click(await item("Made-up Small"));
      fireEvent.click(effort("Low"));
      await act(async () => {});
      expect(agents.choose.mock.calls).toEqual([["claude_code", "made-small", null]]);
    });

    it("saves a model once, and not the one in use", async () => {
      const { agents } = show({ status: saved({ cli: "codex" }) });
      await open();
      fireEvent.click(await item("Made-up Large"));
      const small = await item("Made-up Small");
      fireEvent.click(small);
      fireEvent.click(small);
      await act(async () => {});
      expect(agents.choose.mock.calls).toEqual([["codex", "made-small", null]]);
    });

    it("saves on top of the last save, before the app has drawn it", async () => {
      const { agents } = show({ status: saved({ cli: "codex" }), onStatus: () => {} });
      await open();
      fireEvent.click(await item("Made-up Small"));
      fireEvent.click(effort("Low"));
      await waitFor(() => expect(agents.choose).toHaveBeenCalledTimes(2));
      expect(agents.choose).toHaveBeenLastCalledWith("codex", "made-small", "low");
    });
  });

  const signedOut = (kind: CliKind): CliAgent => ({
    kind,
    state: { status: "signed_out" },
    models: [],
  });
  const ready = (kind: CliKind): CliAgent => ({ kind, state: READY, models: MODELS });
  const checking = () => screen.queryByText("Checking your agents…");

  it("lists the agents once, when all of them have answered", async () => {
    const agents = makeAgents();
    let answer = (_: CliAgent) => {};
    agents.check.mockImplementation((kind) =>
      kind === "codex"
        ? new Promise((resolve) => {
            answer = resolve;
          })
        : Promise.resolve(ready(kind)),
    );
    show({ agents });
    await open();
    await act(async () => {});
    expect(checking()).toBeTruthy();
    expect(names()).toEqual([]);
    expect(screen.getByRole("button", { name: "Agent settings…" })).toBeTruthy();

    await act(async () => answer(ready("codex")));
    expect(names()).toHaveLength(2);
    expect(checking()).toBeNull();
    browse("Codex");
    expect(names()).toHaveLength(2);
  });

  it("keeps the last list while open again, and shows news the next time", async () => {
    const agents = makeAgents();
    show({ agents, status: saved({ cli: "claude_code" }) });
    await open();
    await item("Made-up Small");
    await close();

    agents.check.mockImplementation(async (kind) => signedOut(kind));
    await open();
    expect(checking()).toBeNull();
    await act(async () => {});
    expect(names()).toHaveLength(2);
    await close();

    await open();
    await act(async () => {});
    expect(names()).toEqual([]);
  });

  it("waits for new answers when the agent in use wasn't ready in the last list", async () => {
    const agents = makeAgents();
    agents.check.mockImplementation(async (kind) => signedOut(kind));
    show({ agents, status: saved({ cli: "claude_code" }) });
    await open();
    await act(async () => {});
    expect(names()).toEqual([]);
    await close();

    agents.check.mockImplementation(async (kind) => ready(kind));
    await open();
    expect(checking()).toBeTruthy();
    await act(async () => {});
    expect(names()).toHaveLength(2);
  });

  it("ignores what an earlier opening heard", async () => {
    const agents = makeAgents();
    let answer = (_: CliAgent) => {};
    const slow = new Promise<CliAgent>((resolve) => {
      answer = resolve;
    });
    agents.check.mockImplementation(async (kind) => (kind === "codex" ? slow : signedOut(kind)));
    show({ agents });
    await open();
    await act(async () => {});
    await close();

    agents.check.mockImplementation(async (kind) => (kind === "codex" ? slow : ready(kind)));
    await open();
    await act(async () => answer(ready("codex")));
    // The first opening heard that Claude Code is signed out.
    expect(names()).toHaveLength(2);
  });

  it("lists the others when a check fails", async () => {
    const agents = makeAgents();
    agents.check.mockImplementation(async (kind) => {
      if (kind === "codex") throw { code: "INTERNAL", message: "made up" };
      return ready(kind);
    });
    show({ agents });
    await open();
    await act(async () => {});
    expect(checking()).toBeNull();
    expect(names()).toHaveLength(2);
    browse("Codex");
    expect(screen.getByRole("dialog").textContent).toContain("Couldn't check");
  });

  it("keeps no list while no agent program is in use", async () => {
    const agents = makeAgents();
    show({ agents });
    await open();
    await item("Made-up Small");
    await close();

    await open();
    expect(checking()).toBeTruthy();
    expect(names()).toEqual([]);
  });
});
