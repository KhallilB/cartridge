// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { RefObject } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { ProjectSnapshot, ProposalSummary } from "../ipc/types";
import { resetActiveCartridgeCountForTests } from "../ui/cartridge";
import { EmulatorPane } from "./EmulatorPane";
import { FRAME_RGBA_BYTES } from "./model";

const tauriMocks = vi.hoisted(() => ({
  isTauri: vi.fn(() => false),
  listen: vi.fn(async (_event: string, _cb: () => void) => () => {}),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => tauriMocks.isTauri(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, cb: () => void) => tauriMocks.listen(event, cb),
}));

const shaOf = (projectId: string, rev: number) => `${projectId}-sha-${rev}`;

function projectAt(rev: number, id = "p1", playtest = true): ProjectSnapshot {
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
    capabilities: [
      { kind: "playtest", available: playtest, reason: playtest ? null : "No emulator here" },
    ],
  };
}

/** Stands in for the Rust EmulatorService: same commands, payload shapes and error codes. */
function fakeBackend(headRev = 1) {
  const emu = {
    headRev,
    loaded: null as { project: string; rev: number } | null,
    frame: 0,
    paused: false,
    speed: 1,
    keys: 0,
    slots: new Map<number, string>(),
  };
  const calls: [string, Record<string, unknown>][] = [];
  const fail = (code: string) => {
    throw { code, message: `raw ${code}` };
  };
  const loadedSha = () => (emu.loaded ? shaOf(emu.loaded.project, emu.loaded.rev) : null);
  const status = () => ({
    project_id: emu.loaded?.project ?? null,
    loaded_rev: emu.loaded?.rev ?? null,
    loaded_artifact_sha256: loadedSha(),
    core_version: emu.loaded ? "mgba" : null,
    frame: emu.frame,
    paused: emu.paused,
    speed: emu.speed,
    keys: emu.keys,
  });
  const handlers: Record<string, (p: Record<string, unknown>) => unknown> = {
    emu_reload_latest: (p) => {
      emu.loaded = { project: String(p.project_id), rev: emu.headRev };
      emu.frame = 0;
      return status();
    },
    emu_pause: (p) => {
      emu.paused = p.paused === true;
      return status();
    },
    emu_set_speed: (p) => {
      emu.speed = Number(p.multiplier);
      return status();
    },
    emu_step_frames: (p) => {
      emu.paused = true;
      emu.frame += Number(p.frames);
      return status();
    },
    emu_input: (p) => {
      emu.keys = Number(p.keys);
      return status();
    },
    emu_save_state: (p) => {
      emu.slots.set(Number(p.slot), loadedSha() ?? "");
      return { artifact_sha256: loadedSha(), core_version: "mgba" };
    },
    emu_load_state: (p) => {
      const saved = emu.slots.get(Number(p.slot));
      if (saved === undefined) return fail("NOT_FOUND");
      return saved === loadedSha() ? status() : fail("STATE_INCOMPATIBLE");
    },
    emu_capture_frame: () =>
      emu.loaded
        ? { status: status(), frame_sha256: `f${emu.frame}` }
        : fail("EMULATOR_NOT_LOADED"),
  };
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: async (name, params) => {
      if (name !== "emu_capture_frame") calls.push([name, params]);
      return handlers[name]?.(params);
    },
    subscribeStudioEvents: () => () => {},
  };
  return { emu, calls, client };
}

const putImageData = vi.fn();
let screenPixels = new Uint8ClampedArray(8);
const fetchFrame = async () => {
  const frame = new ArrayBuffer(FRAME_RGBA_BYTES);
  new Uint8Array(frame)[0] = 1;
  return frame;
};
const FRAME_MS = 16;
const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
const game = () => screen.getByRole("application", { name: /Game screen/ });
const dock = () => screen.getByRole("button", { name: /^Look inside/ });
const press = (name: RegExp | string) => {
  fireEvent.click(screen.getByRole("button", { name }));
  return advance(FRAME_MS);
};
const reloadShortcut = (target: Element | Window = window) =>
  fireEvent.keyDown(target, { key: "r", code: "KeyR", metaKey: true });

async function playing(backend = fakeBackend()) {
  const onNotify = vi.fn();
  const pane = (project: ProjectSnapshot | null) => (
    <EmulatorPane
      client={backend.client}
      project={project}
      fetchFrame={fetchFrame}
      onNotify={onNotify}
    />
  );
  const view = render(pane(projectAt(backend.emu.headRev)));
  await advance(FRAME_MS);
  await press(/^Play$/);
  backend.calls.length = 0;
  return { ...backend, onNotify, show: (p: ProjectSnapshot | null) => view.rerender(pane(p)) };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ImageData",
    class {
      constructor(
        readonly data: Uint8ClampedArray,
        readonly width: number,
        readonly height: number,
      ) {}
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(((kind: string) =>
    kind === "2d"
      ? // Any other drawing call, such as the controller's, does nothing.
        new Proxy({ putImageData, getImageData: () => ({ data: screenPixels }) } as object, {
          get: (known, name) => Reflect.get(known, name) ?? (() => {}),
        })
      : null) as never);
  screenPixels = new Uint8ClampedArray([1, 0, 0, 0, 2, 0, 0, 0]);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:image/png;base64,AA==");
});

afterEach(() => {
  cleanup();
  resetActiveCartridgeCountForTests();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  putImageData.mockReset();
});

describe("EmulatorPane projects", () => {
  it("never shows another project's game, and silences it when the project changes", async () => {
    const { emu, calls, show } = await playing();
    await press("Load state");
    expect(screen.getByRole("alert")).toBeTruthy();
    calls.length = 0;
    show(null);
    await advance(FRAME_MS);
    expect(emu.paused).toBe(true);
    show(projectAt(0, "p2"));
    await advance(FRAME_MS);
    expect(screen.queryByRole("application")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(emu.paused).toBe(true);

    emu.headRev = 0;
    await press(/^Play$/);
    expect(game()).toBeTruthy();
    expect(emu).toMatchObject({ loaded: { project: "p2", rev: 0 }, paused: false });
    expect(calls.map(([name]) => name)).toEqual(["emu_pause", "emu_reload_latest", "emu_pause"]);
  });
});

describe("EmulatorPane suggestions", () => {
  it("stops offering a suggestion when it expires, with nothing else happening", async () => {
    const suggestion = (id: string, seconds: number): ProposalSummary => ({
      id,
      project_id: "p1",
      request_id: id,
      expected_revision: 1,
      patch_json: JSON.stringify({ kind: "revert_to_revision", target_revision: 0 }),
      status: "pending",
      reject_reason: null,
      expires_at: Math.floor(Date.now() / 1000) + seconds,
      created_at: 0,
    });
    const { client } = fakeBackend();
    const proposals = [suggestion("a", 5), suggestion("b", 20)];
    render(<EmulatorPane client={client} project={projectAt(1)} proposals={proposals} />);
    expect(screen.getByText("2 suggestions waiting")).toBeTruthy();
    await advance(10_000);
    expect(screen.getByText("1 suggestion waiting")).toBeTruthy();
    await advance(15_000);
    expect(screen.queryByText(/waiting$/)).toBeNull();
  });
});

/** Holds back one command's answer until `release` is called. */
function slow(backend: ReturnType<typeof fakeBackend>, command: string) {
  const invoke = backend.client.invokeCommand;
  let release = () => {};
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  Object.assign(backend.client, {
    invokeCommand: async (name: string, params: Record<string, unknown>) => {
      if (name === command) await gate;
      return invoke(name, params);
    },
  });
  return () => release();
}

describe("EmulatorPane while switching projects", () => {
  it("stops a game whose first load finishes after the user moved on", async () => {
    const backend = fakeBackend();
    const release = slow(backend, "emu_reload_latest");
    const pane = (p: ProjectSnapshot | null) => (
      <EmulatorPane client={backend.client} project={p} fetchFrame={fetchFrame} />
    );
    const view = render(pane(projectAt(1)));
    await advance(FRAME_MS);
    fireEvent.click(screen.getByRole("button", { name: /^Play$/ }));
    view.rerender(pane(null));
    view.rerender(pane(projectAt(0, "p2")));
    release();
    await advance(FRAME_MS);
    expect(backend.emu).toMatchObject({ loaded: { project: "p1" }, paused: true });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([
    ["closes it", "p1", null, true],
    ["opens another one", "p1", projectAt(0, "p2"), true],
    ["opens another one, unless an agent runs a third", "p3", projectAt(0, "p2"), false],
  ])("pauses a project's unseen game when the user %s", async (_case, running, next, paused) => {
    const backend = fakeBackend();
    backend.emu.loaded = { project: running, rev: 1 };
    const pane = (p: ProjectSnapshot | null) => (
      <EmulatorPane client={backend.client} project={p} fetchFrame={fetchFrame} />
    );
    const view = render(pane(projectAt(1)));
    // No time passes, so the first status answer has not arrived yet.
    view.rerender(pane(next));
    await advance(1000);
    expect(backend.emu.paused).toBe(paused);
  });

  it("plays the next project at once while an agent's script holds up status reads", async () => {
    const { client, emu, show } = await playing();
    const invoke = client.invokeCommand;
    let scriptEnds = () => {};
    const script = new Promise<void>((resolve) => {
      scriptEnds = resolve;
    });
    Object.assign(client, {
      invokeCommand: async (name: string, params: Record<string, unknown>) => {
        const answer = await invoke(name, params);
        if (name === "emu_capture_frame") await script;
        return answer;
      },
    });
    show(projectAt(0, "p2"));
    await advance(FRAME_MS);
    emu.headRev = 0;
    await press(/^Play$/);
    expect(emu.loaded?.project).toBe("p2");

    // The held-up answer still describes the old game, so it must not pause the new one.
    scriptEnds();
    await advance(FRAME_MS);
    expect(emu.paused).toBe(false);
  });

  it("says so when the game left behind could not be paused", async () => {
    const backend = fakeBackend();
    const { show } = await playing(backend);
    const invoke = backend.client.invokeCommand;
    Object.assign(backend.client, {
      invokeCommand: async (name: string, params: Record<string, unknown>) => {
        if (name === "emu_pause") throw { code: "INTERNAL", message: "emulator task failed" };
        return invoke(name, params);
      },
    });
    show(null);
    await advance(FRAME_MS);
    expect(screen.getByRole("alert").textContent).toContain("emulator task failed");
    show(projectAt(0, "p2"));
    await advance(FRAME_MS);
    expect(screen.getByRole("alert").textContent).toContain("emulator task failed");
  });
});

describe("EmulatorPane focus", () => {
  it("gives the keyboard to the game after Play", async () => {
    await playing();
    expect(document.activeElement).toBe(game());
  });

  it("leaves focus in a dialog opened while the reload was running", async () => {
    const backend = fakeBackend();
    await playing(backend);
    const release = slow(backend, "emu_reload_latest");
    reloadShortcut();
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    const search = dialog.appendChild(document.createElement("input"));
    document.body.append(dialog);
    search.focus();
    release();
    await advance(FRAME_MS);
    expect(document.activeElement).toBe(search);
    dialog.remove();
  });
});

describe("EmulatorPane reload", () => {
  it("says when a newer version is ready and loads it on Cmd+R", async () => {
    const { emu, calls, show } = await playing();
    expect(dock().getAttribute("data-seated")).toBe("true");

    emu.headRev = 2;
    show(projectAt(2));
    expect(dock().getAttribute("data-seated")).toBe("false");
    expect(screen.getByText(/A newer version is ready/)).toBeTruthy();

    expect(reloadShortcut()).toBe(false);
    await advance(FRAME_MS);
    expect(calls).toEqual([["emu_reload_latest", { project_id: "p1" }]]);
    expect(dock().getAttribute("data-seated")).toBe("true");
    expect(screen.getByText(/Playing · v2/)).toBeTruthy();
  });

  it("lets another pane load the latest version of the open project, until it unmounts", async () => {
    const { emu, calls, client } = fakeBackend();
    const reloadRef: RefObject<(() => Promise<void>) | null> = { current: null };
    const pane = (project: ProjectSnapshot) => (
      <EmulatorPane
        client={client}
        project={project}
        fetchFrame={fetchFrame}
        reloadRef={reloadRef}
      />
    );
    const view = render(pane(projectAt(1)));
    await act(async () => reloadRef.current?.());
    expect(emu).toMatchObject({ loaded: { project: "p1", rev: 1 }, paused: false });
    expect(game()).toBeTruthy();

    view.rerender(pane(projectAt(1, "p2")));
    await advance(FRAME_MS);
    calls.length = 0;
    await act(async () => reloadRef.current?.());
    expect(calls[0]).toEqual(["emu_reload_latest", { project_id: "p2" }]);
    expect(emu.loaded).toEqual({ project: "p2", rev: 1 });

    view.unmount();
    expect(reloadRef.current).toBeNull();
  });

  it("opens Look Inside from the cartridge, and leaves the running game alone", async () => {
    const backend = fakeBackend();
    const onLookInside = vi.fn();
    render(
      <EmulatorPane
        client={backend.client}
        project={projectAt(1)}
        fetchFrame={fetchFrame}
        onLookInside={onLookInside}
      />,
    );
    await advance(FRAME_MS);
    backend.calls.length = 0;
    fireEvent.click(dock());
    await advance(FRAME_MS);
    expect(onLookInside).toHaveBeenCalledTimes(1);
    expect(backend.calls).toEqual([]);
  });

  it("keeps Cmd+R from reloading the WebView with no project or no emulator", async () => {
    const { client, calls } = fakeBackend();
    const { rerender } = render(<EmulatorPane client={client} project={null} />);
    expect(reloadShortcut()).toBe(false);
    rerender(<EmulatorPane client={client} project={projectAt(1, "p1", false)} />);
    expect(reloadShortcut()).toBe(false);
    await advance(FRAME_MS);
    expect(calls).toEqual([]);
    expect(screen.getByText(/No emulator here/)).toBeTruthy();
  });

  it("reloads once while Cmd+R is held down", async () => {
    const { calls } = await playing();
    reloadShortcut();
    const held = { key: "r", code: "KeyR", metaKey: true, repeat: true };
    expect(fireEvent.keyDown(window, held)).toBe(false);
    await advance(FRAME_MS);
    expect(calls).toHaveLength(1);
  });

  it("says when the emulator stops answering, and clears it once it does", async () => {
    const backend = fakeBackend();
    await playing(backend);
    const invoke = backend.client.invokeCommand;
    Object.assign(backend.client, {
      invokeCommand: async () => {
        throw { code: "INTERNAL", message: "emulator task failed" };
      },
    });
    await advance(600);
    expect(screen.getByRole("alert").textContent).toContain("emulator task failed");
    Object.assign(backend.client, { invokeCommand: invoke });
    await advance(600);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows why a reload failed and leaves the cartridge raised", async () => {
    const backend = fakeBackend();
    const invoke = backend.client.invokeCommand;
    const client: StudioClient = {
      ...backend.client,
      invokeCommand: async (name, params) => {
        if (name === "emu_reload_latest") throw { code: "EMULATOR_FAILED", message: "bad ROM" };
        return invoke(name, params);
      },
    };
    render(<EmulatorPane client={client} project={projectAt(1)} fetchFrame={fetchFrame} />);
    reloadShortcut();
    await advance(FRAME_MS);
    expect(screen.getByRole("alert").textContent).toContain("bad ROM");
    expect(dock().getAttribute("data-seated")).toBe("false");
  });
});

describe("EmulatorPane controls", () => {
  it("drives pause, resume, frame step and speed", async () => {
    const { calls } = await playing();
    await press("Pause");
    await press("Resume");
    await press("Next frame");
    await press("2x");
    await press("4x");
    expect(calls).toEqual([
      ["emu_pause", { paused: true }],
      ["emu_pause", { paused: false }],
      ["emu_step_frames", { frames: 1 }],
      ["emu_set_speed", { multiplier: 2 }],
      ["emu_set_speed", { multiplier: 4 }],
    ]);
    expect(screen.getByRole("button", { name: "4x" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("sends held GBA buttons to the emulator", async () => {
    const { calls } = await playing();
    fireEvent.keyDown(game(), { code: "KeyX" });
    fireEvent.keyUp(game(), { code: "KeyX" });
    await advance(FRAME_MS);
    expect(calls).toEqual([
      ["emu_input", { keys: 1 }],
      ["emu_input", { keys: 0 }],
    ]);
  });

  it("keeps the controller out of the game while Controls is open", async () => {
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
    const { calls } = await playing();
    pressed.add(1);
    await advance(FRAME_MS * 2);
    expect(calls).toEqual([["emu_input", { keys: 1 }]]);

    await press(/^Controls/);
    await advance(FRAME_MS * 2);
    pressed.add(0);
    await advance(FRAME_MS * 2);
    expect(calls.slice(1)).toEqual([["emu_input", { keys: 0 }]]);

    pressed.clear();
    await press("Done");
    pressed.add(0);
    await advance(FRAME_MS * 2);
    expect(calls.slice(2)).toEqual([["emu_input", { keys: 2 }]]);
  });

  it("shows the game on the cartridge, as it looked at the last save or reload", async () => {
    const picture = vi.spyOn(HTMLCanvasElement.prototype, "toDataURL");
    const shown = () => document.querySelector(".crt-cartridge-art")?.getAttribute("src");
    picture.mockReturnValue("data:first");
    await playing();
    await advance(FRAME_MS * 2);
    picture.mockReturnValue("data:later");
    await advance(FRAME_MS * 10);
    expect(shown()).toBe("data:first");
    await press("Save state");
    expect(shown()).toBe("data:later");
    picture.mockReturnValue("data:reloaded");
    reloadShortcut();
    await advance(FRAME_MS);
    expect(shown()).toBe("data:reloaded");
  });

  it("never replaces the cartridge picture with a blank screen", async () => {
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:first");
    await playing();
    await advance(FRAME_MS * 2);
    // Reloading while paused leaves the screen empty until the next step.
    screenPixels = new Uint8ClampedArray(8);
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:blank");
    await press("Save state");
    expect(document.querySelector(".crt-cartridge-art")?.getAttribute("src")).toBe("data:first");
  });

  it("says when the emulator refuses a button press", async () => {
    const backend = fakeBackend();
    const invoke = backend.client.invokeCommand;
    Object.assign(backend.client, {
      invokeCommand: async (name: string, params: Record<string, unknown>) => {
        if (name === "emu_input") throw { code: "INTERNAL", message: "emulator task failed" };
        return invoke(name, params);
      },
    });
    await playing(backend);
    fireEvent.keyDown(game(), { code: "KeyX" });
    await advance(FRAME_MS);
    expect(screen.getByRole("alert").textContent).toContain("emulator task failed");
    Object.assign(backend.client, { invokeCommand: invoke });
    fireEvent.keyUp(game(), { code: "KeyX" });
    await advance(FRAME_MS);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("saves and loads a state, and explains one from another build", async () => {
    const { emu, show, calls, onNotify } = await playing();
    await press("Load state");
    expect(screen.getByRole("alert").textContent).toContain("Slot 0 is empty");
    await press("Save state");
    expect(onNotify).toHaveBeenCalledWith(expect.objectContaining({ title: "Saved to slot 0" }));
    expect(screen.queryByRole("alert")).toBeNull();
    await press("Load state");
    expect(screen.queryByRole("alert")).toBeNull();

    emu.headRev = 2;
    show(projectAt(2));
    reloadShortcut();
    await advance(FRAME_MS);
    await press("Load state");
    expect(screen.getByRole("alert").textContent).toContain("another version of this one");
    expect(calls.at(-1)).toEqual(["emu_load_state", { slot: 0 }]);
    expect(game()).toBeTruthy();
  });

  it("copies a PNG of the game to the clipboard", async () => {
    const write = vi.fn(async (_items: unknown[]) => {});
    vi.stubGlobal("navigator", { ...navigator, clipboard: { write } });
    vi.stubGlobal(
      "ClipboardItem",
      class {
        constructor(readonly items: Record<string, Promise<Blob>>) {}
      },
    );
    const png = new Blob(["png"], { type: "image/png" });
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((done) => done(png));
    const { onNotify } = await playing();
    await press("Copy screenshot");
    const item = write.mock.calls[0]?.[0]?.[0] as { items: Record<string, Promise<Blob>> };
    expect(await item.items["image/png"]).toBe(png);
    expect(onNotify).toHaveBeenCalledWith(expect.objectContaining({ title: "Screenshot copied" }));
  });

  it("packs Step/Screenshot as icon buttons and unifies dock + save states in one compact deck", async () => {
    await playing();
    const stepBtn = screen.getByRole("button", { name: "Next frame" });
    const shotBtn = screen.getByRole("button", { name: "Copy screenshot" });
    expect(stepBtn.textContent?.trim()).toBe("");
    expect(shotBtn.textContent?.trim()).toBe("");
    expect(stepBtn.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
    expect(shotBtn.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");

    const deck = document.querySelector(".emu-deck");
    expect(deck).not.toBeNull();
    expect(deck?.contains(dock())).toBe(true);
    expect(deck?.contains(screen.getByRole("button", { name: "Save state" }))).toBe(true);
    expect(deck?.contains(screen.getByRole("button", { name: "Load state" }))).toBe(true);
  });

  it("restarts via the transport Restart button and ignores Cmd+Shift+R", async () => {
    const { calls } = await playing();
    const before = calls.filter(([n]) => n === "emu_reload_latest").length;

    // Cmd+Shift+R is reserved for window reload and must not trigger emulator reload.
    fireEvent.keyDown(window, { key: "r", metaKey: true, shiftKey: true });
    await advance(FRAME_MS);
    expect(calls.filter(([n]) => n === "emu_reload_latest").length).toBe(before);

    // Clicking the Restart icon button reloads the emulator cleanly.
    await press("Restart game");
    expect(calls.filter(([n]) => n === "emu_reload_latest").length).toBe(before + 1);
  });

  it("subscribes to Tauri emulator:reload, reloads on event, and cleans up on normal or pre-resolve unmount", async () => {
    tauriMocks.isTauri.mockReturnValue(true);
    let deliver: (() => void) | null = null;
    let latestUnlisten = vi.fn();
    tauriMocks.listen.mockImplementation(async (event, cb) => {
      expect(event).toBe("emulator:reload");
      deliver = cb;
      latestUnlisten = vi.fn();
      return latestUnlisten;
    });

    try {
      const { calls } = await playing();
      const before = calls.filter(([n]) => n === "emu_reload_latest").length;
      expect(deliver).not.toBeNull();

      act(() => deliver?.());
      await advance(FRAME_MS);
      expect(calls.filter(([n]) => n === "emu_reload_latest").length).toBe(before + 1);

      cleanup();
      expect(latestUnlisten).toHaveBeenCalledTimes(1);

      // Registration resolving after unmount must unlisten immediately and ignore late events.
      let resolveLate: ((fn: () => void) => void) | null = null;
      let lateDeliver: (() => void) | null = null;
      const lateUnlisten = vi.fn();
      tauriMocks.listen.mockImplementationOnce((event, cb) => {
        expect(event).toBe("emulator:reload");
        lateDeliver = cb;
        return new Promise<() => void>((resolve) => {
          resolveLate = resolve;
        });
      });

      const second = fakeBackend();
      const view = render(
        <EmulatorPane client={second.client} project={projectAt(1)} fetchFrame={fetchFrame} />,
      );
      view.unmount();
      await act(async () => {
        resolveLate?.(lateUnlisten);
        await Promise.resolve();
      });
      expect(lateUnlisten).toHaveBeenCalledTimes(1);

      act(() => lateDeliver?.());
      await advance(FRAME_MS);
      expect(second.calls.filter(([n]) => n === "emu_reload_latest").length).toBe(0);
    } finally {
      tauriMocks.isTauri.mockReturnValue(false);
      tauriMocks.listen.mockReset();
      tauriMocks.listen.mockImplementation(async () => () => {});
    }
  });

  it("returns focus to the game when Controls was opened from it", async () => {
    await playing();
    game().focus();
    fireEvent.keyDown(game(), { key: ",", metaKey: true });
    await advance(FRAME_MS);
    await press("Done");
    expect(document.activeElement).toBe(game());

    await press("Controls");
    await press("Done");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Controls" }));
  });

  it("returns focus to the game when what opened Controls has gone", async () => {
    render(
      <EmulatorPane client={fakeBackend().client} project={projectAt(0)} fetchFrame={fetchFrame} />,
    );
    await advance(FRAME_MS);
    screen.getByRole("button", { name: "Play" }).focus();
    fireEvent.keyDown(window, { key: ",", metaKey: true });
    await advance(FRAME_MS);
    reloadShortcut();
    await advance(FRAME_MS * 2);
    await press("Done");
    expect(document.activeElement).toBe(game());
  });

  it("never opens Controls later for a shortcut or project that is gone", async () => {
    const { show } = await playing();
    const controls = () => screen.queryByRole("dialog", { name: "Controls" });
    show(null);
    fireEvent.keyDown(window, { key: ",", metaKey: true });
    show(projectAt(0));
    await advance(FRAME_MS);
    expect(controls()).toBeNull();

    await press("Controls");
    expect(controls()).toBeTruthy();
    show(null);
    show(projectAt(0));
    await advance(FRAME_MS);
    expect(controls()).toBeNull();
  });

  it("shows controller status badge and opens Controls dialog via button or Cmd+,", async () => {
    const origGetGamepads = navigator.getGamepads;
    Object.defineProperty(navigator, "getGamepads", {
      configurable: true,
      value: () => [],
    });
    try {
      await playing();
      expect(screen.getByText("Keyboard only")).toBeTruthy();

      const trigger = screen.getByRole("button", { name: "Controls" });
      fireEvent.click(trigger);
      expect(screen.getByRole("dialog", { name: "Controls" })).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Done" }));
      expect(screen.queryByRole("dialog", { name: "Controls" })).toBeNull();

      fireEvent.keyDown(window, { key: ",", metaKey: true });
      expect(screen.getByRole("dialog", { name: "Controls" })).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Done" }));

      Object.defineProperty(navigator, "getGamepads", {
        configurable: true,
        value: () => [{ id: "Pro Controller", index: 0, connected: true, buttons: [], axes: [] }],
      });
      act(() => {
        window.dispatchEvent(new Event("gamepadconnected"));
      });
      expect(screen.getByText("Gamepad: Pro Controller")).toBeTruthy();
    } finally {
      Object.defineProperty(navigator, "getGamepads", {
        configurable: true,
        value: origGetGamepads,
      });
    }
  });
});
