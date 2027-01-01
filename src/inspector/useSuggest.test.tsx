// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntityResource } from "../ipc/types";
import { useSuggest } from "./useSuggest";

afterEach(cleanup);

const RESOURCE: EntityResource = {
  kind: "entity",
  ref: "Change Pier: Glow to 7",
  op: "update",
  schema_id: "lamps",
  id: "lamp-1",
  fields: { glow: { kind: "u8", value: 7 } },
};
type Params = Readonly<Record<string, unknown>>;
const answer = ({ mode, request_id }: Params, status = "pending") => ({
  project_id: "p1",
  rev: 4,
  mode,
  ok: true,
  resolved_order: [],
  resolved_refs: {},
  planned_operations: [],
  patch_count: 1,
  bytes_changed: 1,
  diagnostics: [],
  ...(mode === "propose" && {
    proposal: {
      id: `prop-${request_id}`,
      project_id: "p1",
      request_id,
      expected_revision: 4,
      patch_json: "{}",
      status,
      reject_reason: null,
      expires_at: 0,
      created_at: 0,
    },
  }),
});

function setup(respond: (params: Params) => unknown) {
  const invokeCommand = vi.fn(async (_: string, params: Params) => respond(params));
  const client = { invokeCommand } as unknown as StudioClient;
  const onSuggested = vi.fn();
  const target = { client, projectId: "p1", rev: 4 };
  const hook = renderHook(({ scope }) => useSuggest(target, scope, onSuggested), {
    initialProps: { scope: "lamp-1" },
  });
  const ids = () =>
    invokeCommand.mock.calls.flatMap(([, p]) => (p.mode === "propose" ? [p.request_id] : []));
  return { ...hook, onSuggested, ids };
}

describe("useSuggest", () => {
  it.each([["lamp-2"], ["lamp-1"]])(
    "tells nobody about an answer that comes once %s was opened instead",
    async (then) => {
      let settle = () => {};
      const { result, rerender, onSuggested, ids } = setup((params) =>
        params.mode === "dry_run"
          ? answer(params)
          : new Promise((resolve) => {
              settle = () => resolve(answer(params));
            }),
      );
      await act(async () => void result.current.suggest(RESOURCE));
      expect(ids()).toHaveLength(1);
      rerender({ scope: "lamp-2" });
      rerender({ scope: then });
      await act(async () => settle());
      // The caller resets the draft on screen when it is told, and that is another's by now.
      expect(onSuggested).not.toHaveBeenCalled();
      expect(result.current.busy).toBeNull();
    },
  );

  it("tries with a new id once the old one stands for a decided suggestion", async () => {
    let status = "rejected";
    const { result, onSuggested, ids } = setup((params) => answer(params, status));
    await act(() => result.current.suggest(RESOURCE));
    expect(onSuggested).not.toHaveBeenCalled();
    status = "pending";
    await act(() => result.current.suggest(RESOURCE));
    const [first, second] = ids();
    expect(second).not.toBe(first);
    expect(onSuggested).toHaveBeenCalledTimes(1);
  });
});
