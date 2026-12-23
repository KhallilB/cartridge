// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useEffect, useState, useSyncExternalStore } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { ProjectSnapshot, StudioEvent } from "../ipc/types";
import { createStudioStore } from "../state/studioStore";
import { resetActiveCartridgeCountForTests } from "../ui/cartridge";
import { EmulatorPane } from "./EmulatorPane";
import { FRAME_RGBA_BYTES } from "./model";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => false }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const shaOf = (id: string, rev: number) => `${id}-sha-${rev}`;

function projectAt(rev = 1, id = "p1"): ProjectSnapshot {
  return {
    project: { id, title: "Homebrew", base_blob_sha256: "base", head_rev: rev, created_at: 0 },
    header: {
      platform_id: "gba",
      title: "HB",
      game_code: "CHB0",
      maker_code: "00",
      version: 0,
      header_checksum_valid: true,
      rom_size: 256,
      sha256: "base",
    },
    head_blob_sha256: shaOf(id, rev),
    capabilities: [{ kind: "playtest", available: true, reason: null }],
  };
}

function makeHarness() {
  const listeners = new Set<(event: StudioEvent) => void>();
  const calls: [string, Record<string, unknown>][] = [];
  const cancelInFlight = vi.fn(async () => {});
  let inputOwner: "human" | "agent" = "human";
  let loaded = false;
  let paused = true;
  let refuseHandoff = false;

  const status = () => ({
    project_id: loaded ? "p1" : null,
    loaded_rev: loaded ? 1 : null,
    loaded_artifact_sha256: loaded ? shaOf("p1", 1) : null,
    core_version: loaded ? "mgba" : null,
    frame: 0,
    paused,
    speed: 1,
    keys: 0,
    input_owner: inputOwner,
  });

  let seq = 0;
  const emit = (kind: StudioEvent["kind"], payload: unknown) => {
    seq += 1;
    const event: StudioEvent = {
      seq,
      project_id: "p1",
      kind,
      payload,
      timestamp_ms: 0,
    };
    act(() => {
      for (const listener of listeners) listener(event);
    });
  };

  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: async (name, params) => {
      calls.push([name, params]);
      if (name === "emu_reload_latest") {
        loaded = true;
        return status();
      }
      if (name === "emu_pause") return status();
      if (name === "emu_capture_frame") return { status: status(), frame_sha256: "f1" };
      if (name === "emu_set_input_owner") {
        if (refuseHandoff) throw { code: "INTERNAL", message: "no handoff" };
        const next = params.owner === "agent" ? "agent" : "human";
        const previous = inputOwner;
        inputOwner = next;
        if (next !== previous) {
          emit("emu.takeover", { owner: next, previous_owner: previous });
        }
        return { owner: next, previous_owner: previous };
      }
      return status();
    },
    subscribeStudioEvents: (onEvent) => {
      listeners.add(onEvent);
      return () => {
        listeners.delete(onEvent);
      };
    },
    mcp: {
      connection: async () => ({
        url: "http://127.0.0.1:1/mcp",
        manifestPath: "/m",
        shimPath: null,
      }),
      sessionToken: async () => "tok",
      outsideAgents: async () => [],
      connectAgent: async (id) => ({ id, installed: true, registration: "current" }),
      cancelInFlight,
    },
  };

  const fetchFrame = async () => new Uint8Array(FRAME_RGBA_BYTES).buffer;
  return {
    client,
    calls,
    emit,
    cancelInFlight,
    fetchFrame,
    getOwner: () => inputOwner,
    /** Changes the backend owner without an event, as a dropped one would. */
    missHandoff: (owner: "human" | "agent") => {
      inputOwner = owner;
    },
    resume: () => {
      paused = false;
    },
    refuseHandoffs: () => {
      refuseHandoff = true;
    },
  };
}

/** Passes the agent's buttons to the pane the way the app does. */
function LivePane({
  client,
  fetchFrame,
  escapeCloses,
}: Pick<ReturnType<typeof makeHarness>, "client" | "fetchFrame"> & { escapeCloses: boolean }) {
  const [store] = useState(() => createStudioStore(client));
  const state = useSyncExternalStore(store.subscribe, store.getSnapshot);
  useEffect(() => {
    void store.connect("p1");
    return () => store.disconnect();
  }, [store]);
  return (
    <EmulatorPane
      client={client}
      project={projectAt()}
      fetchFrame={fetchFrame}
      agentKeys={state.emuAgentKeys}
      escapeCloses={escapeCloses}
    />
  );
}

async function boot({ escapeCloses = false } = {}) {
  const h = makeHarness();
  render(<LivePane client={h.client} fetchFrame={h.fetchFrame} escapeCloses={escapeCloses} />);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    await Promise.resolve();
  });
  return h;
}

beforeEach(() => {
  vi.useFakeTimers();
  resetActiveCartridgeCountForTests();
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const controller = () => screen.getByRole("region", { name: "Controller" }).textContent;

describe("EmulatorPane controller and human takeover", () => {
  it("shows the agent's buttons as it presses them", async () => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(controller()).toContain("Agent is playing");

    // A=1 | Select=4 | Up=64 | L=512
    h.emit("emu.input", { keys: 1 | 4 | 64 | 512, source: "agent", frame: 10 });
    expect(controller()).toContain("L + Up + Select + A");
  });

  it("presses the game's buttons from the picture, and takes the controls back", async () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 0, 400, 181),
    );
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(() => vi.advanceTimersByTimeAsync(600));
    const picture = screen.getByTestId("controller-picture");
    const onA = { pointerId: 1, clientX: 351, clientY: 100 };
    fireEvent.pointerDown(picture, onA);
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(h.getOwner()).toBe("human");
    expect(h.calls.filter(([name]) => name === "emu_input").at(-1)?.[1]).toEqual({ keys: 1 });
    expect(controller()).toContain("You're playing");

    // Leaving the app must not keep the button down.
    fireEvent.blur(window);
    fireEvent.focus(window);
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(h.calls.filter(([name]) => name === "emu_input").at(-1)?.[1]).toEqual({ keys: 0 });
  });

  it("immediately revokes agent lease on emulator click or keydown", async () => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.getOwner()).toBe("agent");

    fireEvent.pointerDown(screen.getByRole("application"));
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.getOwner()).toBe("human");

    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.getOwner()).toBe("agent");

    // Any key counts, not just the game's buttons.
    fireEvent.keyDown(screen.getByRole("application"), { code: "KeyP", key: "p" });
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.getOwner()).toBe("human");
  });

  it("hides the agent's buttons after a takeover, even if its last press is reported late", async () => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await Promise.resolve();
    });
    fireEvent.pointerDown(screen.getByRole("application"));
    await act(async () => {
      await Promise.resolve();
    });
    h.emit("emu.input", { keys: 1, source: "agent", frame: 10 });
    expect(controller()).toContain("You're playing");
    expect(controller()).toContain("Nothing pressed");
  });

  it("keeps holding the key that took over", async () => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    fireEvent.keyDown(screen.getByRole("application"), { code: "KeyZ", key: "z" });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    const sent = h.calls.filter(([name]) => name === "emu_set_input_owner" || name === "emu_input");
    expect(sent.slice(1)).toEqual([
      ["emu_set_input_owner", { owner: "human" }],
      ["emu_input", { keys: expect.any(Number) }],
    ]);
    expect(sent.at(-1)?.[1].keys).not.toBe(0);
  });

  it("learns the owner from polling when the takeover event was missed", async () => {
    const h = await boot();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    h.missHandoff("agent");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });

    fireEvent.pointerDown(screen.getByRole("application"));
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.getOwner()).toBe("human");
  });

  it("still lets the player take over after a handoff failed", async () => {
    const h = await boot();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    h.missHandoff("agent");
    h.refuseHandoffs();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(600);
    });
    const attempts = () => h.calls.filter(([name]) => name === "emu_set_input_owner").length;

    for (const expected of [1, 2]) {
      fireEvent.pointerDown(screen.getByRole("application"));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(attempts()).toBe(expected);
      expect(controller()).toContain("Agent is playing");
    }
  });

  it("leaves the agent running when Escape was used by something else", async () => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await Promise.resolve();
    });
    render(
      <>
        <input aria-label="elsewhere" onKeyDown={(e) => e.preventDefault()} />
        <dialog open>
          <input aria-label="in a dialog" />
        </dialog>
      </>,
    );
    for (const name of ["elsewhere", "in a dialog"]) {
      fireEvent.keyDown(screen.getByRole("textbox", { name }), { key: "Escape" });
    }
    expect(h.cancelInFlight).not.toHaveBeenCalled();
    expect(h.getOwner()).toBe("agent");
  });

  it.each([
    { escapeCloses: false, does: "stops the agent", stops: 1, owner: "human" },
    { escapeCloses: true, does: "leaves the agent for a panel to close", stops: 0, owner: "agent" },
  ])("$does on the first Escape with a tooltip open", async ({ escapeCloses, stops, owner }) => {
    const h = await boot({ escapeCloses });
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      screen.getByRole("button", { name: "Next frame" }).focus();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(screen.getByText("Next frame", { selector: ".kb-tooltip" })).toBeTruthy();

    fireEvent.keyDown(document.activeElement as Element, { key: "Escape" });
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.cancelInFlight).toHaveBeenCalledTimes(stops);
    expect(h.getOwner()).toBe(owner);
  });

  it.each(["metaKey", "ctrlKey"])("does not take over for a %s shortcut", async (modifier) => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(() => vi.advanceTimersByTimeAsync(600));
    const game = screen.getByRole("application");
    game.focus();
    fireEvent.keyDown(game, { key: ",", code: "Comma", [modifier]: true });
    await act(() => vi.advanceTimersByTimeAsync(600));
    expect(screen.getByRole("dialog", { name: "Controls" })).toBeTruthy();
    expect(h.getOwner()).toBe("agent");
  });

  it("leaves the agent playing while the player sets up Controls", async () => {
    const pressed = new Set<number>();
    vi.stubGlobal("navigator", {
      getGamepads: () => [
        {
          id: "Pad",
          connected: true,
          axes: [0, 0],
          buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: pressed.has(i) })),
        },
      ],
    });
    const wait = () => act(() => vi.advanceTimersByTimeAsync(600));
    const h = await boot();
    h.resume();
    screen.getByRole("application").focus();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    fireEvent.click(screen.getByRole("button", { name: "Controls" }));
    await wait();
    pressed.add(0);
    await wait();
    fireEvent.keyDown(document.activeElement as Element, { key: "Escape" });
    pressed.clear();
    await wait();
    expect(screen.queryByRole("dialog", { name: "Controls" })).toBeNull();
    expect(h.cancelInFlight).not.toHaveBeenCalled();
    expect(h.getOwner()).toBe("agent");

    screen.getByRole("application").focus();
    pressed.add(0);
    await wait();
    expect(h.getOwner()).toBe("human");
  });

  it("cancels in-flight MCP calls on Stop Agent button and Escape key", async () => {
    const h = await boot();
    fireEvent.click(screen.getByRole("button", { name: "Let agent play" }));
    await act(async () => {
      await Promise.resolve();
    });

    fireEvent.click(screen.getByRole("button", { name: /Stop Agent/i }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.cancelInFlight).toHaveBeenCalledTimes(1);
    expect(h.getOwner()).toBe("human");

    fireEvent.keyDown(window, { key: "Escape", code: "Escape" });
    await act(async () => {
      await Promise.resolve();
    });
    expect(h.cancelInFlight).toHaveBeenCalledTimes(2);
  });
});
