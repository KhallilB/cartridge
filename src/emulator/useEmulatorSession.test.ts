// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { useEmulatorSession } from "./useEmulatorSession";

type Reply = { readonly value: unknown; readonly afterMs: number };

const statusWith = (paused: boolean) => ({
  project_id: "p1",
  loaded_rev: 1,
  loaded_artifact_sha256: "aa",
  core_version: "mgba",
  frame: 5,
  paused,
  speed: 1,
  keys: 0,
});
const captureWith = (paused: boolean) => ({ status: statusWith(paused), frame_sha256: "f5" });
const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

function session(reply: (name: string, params: Record<string, unknown>) => Reply) {
  const landed: unknown[] = [];
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (name, params) => {
      const { value, afterMs } = reply(name, params);
      await new Promise((resolve) => setTimeout(resolve, afterMs));
      if (name !== "emu_capture_frame") landed.push(params);
      return value;
    },
  };
  return { landed, hook: renderHook(() => useEmulatorSession(client, true)).result };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("lands commands in the order they were issued, even when the first is slow", async () => {
  const { landed, hook } = session((_name, params) => ({
    value: statusWith(false),
    afterMs: params.keys === 1 ? 50 : 0,
  }));
  void hook.current.run("emu_input", { keys: 1 });
  void hook.current.run("emu_input", { keys: 0 });
  await advance(100);
  expect(landed).toEqual([{ keys: 1 }, { keys: 0 }]);
});

it("ignores a status poll that a newer command overtook", async () => {
  const { hook } = session((name) =>
    name === "emu_capture_frame"
      ? { value: captureWith(false), afterMs: 100 }
      : { value: statusWith(true), afterMs: 0 },
  );
  await advance(10);
  await act(async () => {
    const done = hook.current.control("emu_pause", { paused: true });
    await vi.advanceTimersByTimeAsync(1);
    await done;
  });
  await advance(120);
  expect(hook.current.view?.status.paused).toBe(true);
});

it("picks up a change another client made", async () => {
  let paused = false;
  const { hook } = session(() => ({ value: captureWith(paused), afterMs: 0 }));
  await advance(10);
  expect(hook.current.view?.status.paused).toBe(false);
  paused = true;
  await advance(600);
  expect(hook.current.view?.status.paused).toBe(true);
});

it("reports a capture it cannot trust instead of showing it", async () => {
  const { hook } = session(() => ({ value: { status: statusWith(false) }, afterMs: 0 }));
  await advance(10);
  expect(hook.current.view).toBeNull();
  expect(hook.current.pollError).toContain("invalid");
});
