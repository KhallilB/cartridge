import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type ParseResult, parseErrorPayload } from "../ipc/contracts";

export interface RuntimeRead<T> {
  /** Last good value, kept on screen while a newer one loads. */
  readonly value: T | null;
  readonly error: string | null;
  /** True while the value still answers an older request. */
  readonly pending: boolean;
  /** Asks again for the same request, such as after an error. */
  readonly retry: () => void;
}

interface Answer<T> {
  readonly value: T | null;
  readonly error: string | null;
  readonly request: string | null;
}

/** Runs a read-only command and drops any result a newer request has replaced. */
export function useRuntimeRead<T>(
  client: StudioClient,
  command: string,
  params: Readonly<Record<string, string | number>>,
  parse: (raw: unknown) => ParseResult<T>,
): RuntimeRead<T> {
  const [state, setState] = useState<Answer<T>>({ value: null, error: null, request: null });
  const [attempt, setAttempt] = useState(0);
  const retry = () => setAttempt((n) => n + 1);
  const request = JSON.stringify(params);

  // biome-ignore lint/correctness/useExhaustiveDependencies: attempt re-runs an unchanged request.
  useEffect(() => {
    let active = true;
    client
      .invokeCommand(command, JSON.parse(request))
      .then((raw) => {
        if (!active) return;
        const parsed = parse(raw);
        setState(
          parsed.ok
            ? { value: parsed.value, error: null, request }
            : { value: null, error: parsed.error, request },
        );
      })
      .catch((err) => {
        if (active) setState({ value: null, error: parseErrorPayload(err).message, request });
      });
    return () => {
      active = false;
    };
  }, [client, command, request, parse, attempt]);

  return { value: state.value, error: state.error, pending: state.request !== request, retry };
}
