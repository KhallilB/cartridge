import { useCallback, useEffect, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { ErrorPayload } from "../ipc/types";
import {
  type EmulatorView,
  type InputOwner,
  parseEmulatorStatus,
  parseFrameCapture,
} from "./model";

const STATUS_POLL_MS = 500;

export type CommandResult =
  | { readonly ok: true; readonly raw: unknown }
  | { readonly ok: false; readonly error: ErrorPayload };

export interface EmulatorSession {
  readonly view: EmulatorView | null;
  readonly pollError: string | null;
  /** Runs commands one at a time, so a key release cannot overtake its press. */
  readonly run: (name: string, params: Record<string, unknown>) => Promise<CommandResult>;
  /** Waits for commands already sent but holds up none, as a script can delay its answer. */
  readonly read: EmulatorSession["run"];
  /** Like `run`, for commands that answer with the new emulator status. */
  readonly control: (name: string, params: Record<string, unknown>) => Promise<CommandResult>;
  /** Hands over the controls. Shows the new owner at once, and the old one again if refused. */
  readonly handOver: (owner: InputOwner) => Promise<CommandResult>;
}

// The frame counter moves constantly while running; ignoring it keeps React idle.
function sameView(a: EmulatorView | null, b: EmulatorView): boolean {
  return (
    a !== null &&
    a.status.projectId === b.status.projectId &&
    a.status.rev === b.status.rev &&
    a.status.artifactSha256 === b.status.artifactSha256 &&
    a.status.paused === b.status.paused &&
    a.status.speed === b.status.speed &&
    a.status.inputOwner === b.status.inputOwner &&
    (!b.status.paused || (a.status.frame === b.status.frame && a.frameSha === b.frameSha))
  );
}

export function useEmulatorSession(client: StudioClient, enabled: boolean): EmulatorSession {
  const [view, setView] = useState<EmulatorView | null>(null);
  const [pollError, setPollError] = useState<string | null>(null);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const issued = useRef(0);
  const pending = useRef(0);

  const read = useCallback<EmulatorSession["read"]>(
    async (name, params) => {
      await queue.current;
      try {
        return { ok: true, raw: await client.invokeCommand(name, params) };
      } catch (err) {
        return { ok: false, error: parseErrorPayload(err) };
      }
    },
    [client],
  );

  const run = useCallback<EmulatorSession["run"]>(
    (name, params) => {
      issued.current += 1;
      pending.current += 1;
      const job = read(name, params).finally(() => {
        pending.current -= 1;
      });
      queue.current = job;
      return job;
    },
    [read],
  );

  const control = useCallback<EmulatorSession["control"]>(
    async (name, params) => {
      const result = await run(name, params);
      if (!result.ok) return result;
      const parsed = parseEmulatorStatus(result.raw);
      if (!parsed.ok) {
        return { ok: false, error: { code: "INVALID_RESPONSE", message: parsed.error } };
      }
      setView(parsed.value && { status: parsed.value, frameSha: null });
      return result;
    },
    [run],
  );

  const handOver = useCallback<EmulatorSession["handOver"]>(
    async (owner) => {
      const show = (inputOwner: InputOwner) =>
        setView((prev) => prev && { ...prev, status: { ...prev.status, inputOwner } });
      show(owner);
      const result = await run("emu_set_input_owner", { owner });
      if (!result.ok) show(owner === "human" ? "agent" : "human");
      return result;
    },
    [run],
  );

  // MCP clients drive the same session and the backend sends no emulator events, so ask.
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    let polling = false;
    const poll = async () => {
      if (polling || pending.current > 0) return;
      polling = true;
      const asked = issued.current;
      try {
        const raw = await client.invokeCommand("emu_capture_frame", {});
        // A command issued meanwhile makes this answer stale.
        if (!active || issued.current !== asked) return;
        const parsed = parseFrameCapture(raw);
        if (!parsed.ok) throw new Error(parsed.error);
        const next = parsed.value;
        setPollError(null);
        setView((prev) => (next && sameView(prev, next) ? prev : next));
      } catch (err) {
        if (!active || issued.current !== asked) return;
        const error = parseErrorPayload(err);
        if (error.code === "EMULATOR_NOT_LOADED") setView(null);
        setPollError(error.code === "EMULATOR_NOT_LOADED" ? null : error.message);
      } finally {
        polling = false;
      }
    };
    void poll();
    const timer = setInterval(() => void poll(), STATUS_POLL_MS);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [client, enabled]);

  return { view, pollError, run, read, control, handOver };
}
