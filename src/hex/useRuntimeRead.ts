import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type ParseResult, parseErrorPayload } from "../ipc/contracts";

export interface RuntimeRead<T> {
  /** Last good value, kept on screen while a newer one loads. */
  readonly value: T | null;
  readonly error: string | null;
}

/** Runs a read-only command and drops any result a newer request has replaced. */
export function useRuntimeRead<T>(
  client: StudioClient,
  command: string,
  params: Readonly<Record<string, string | number>>,
  parse: (raw: unknown) => ParseResult<T>,
): RuntimeRead<T> {
  const [state, setState] = useState<RuntimeRead<T>>({ value: null, error: null });
  const request = JSON.stringify(params);

  useEffect(() => {
    let active = true;
    client
      .invokeCommand(command, JSON.parse(request))
      .then((raw) => {
        if (!active) return;
        const parsed = parse(raw);
        setState(
          parsed.ok ? { value: parsed.value, error: null } : { value: null, error: parsed.error },
        );
      })
      .catch((err) => {
        if (active) setState({ value: null, error: parseErrorPayload(err).message });
      });
    return () => {
      active = false;
    };
  }, [client, command, request, parse]);

  return state;
}
