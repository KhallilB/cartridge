// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { RecordEdit } from "./model";
import { useEditedRecords } from "./useEditedRecords";

afterEach(cleanup);

const EDITS: readonly RecordEdit[] = [{ schemaId: "enemies", entityId: "7", fields: {} }];

/** Holds every reply until the test sends it, by version. */
function open(rev: number) {
  const replies = new Map<number, () => void>();
  const client: StudioClient = {
    mode: "preview",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: (_name, params) =>
      new Promise((resolve) => {
        const asked = Number(params.rev);
        const fields = { level: { kind: "u8", value: asked } };
        const records = [{ schema_id: "enemies", id: "7", fields }];
        replies.set(asked, () => resolve({ project_id: "p", rev: asked, records }));
      }),
  };
  const hook = renderHook((at: number) => useEditedRecords(client, "p", at, EDITS), {
    initialProps: rev,
  });
  const reply = (at: number) => act(async () => replies.get(at)?.());
  const levels = () => hook.result.current.map((r) => r.fields.level?.value);
  return { ...hook, reply, levels };
}

it("ignores a reply for a version that is no longer shown", async () => {
  const { rerender, reply, levels } = open(1);
  rerender(2);
  await reply(1);
  expect(levels()).toEqual([]);
  await reply(2);
  expect(levels()).toEqual([2]);
});

it("never shows the last version's records as the next one's", async () => {
  const { rerender, reply, levels } = open(1);
  await reply(1);
  expect(levels()).toEqual([1]);
  rerender(2);
  expect(levels()).toEqual([]);
});

it("ignores a reply after the card is gone", async () => {
  const errors = vi.spyOn(console, "error").mockImplementation(() => {});
  const { unmount, reply, levels } = open(1);
  unmount();
  await reply(1);
  expect(levels()).toEqual([]);
  expect(errors).not.toHaveBeenCalled();
  errors.mockRestore();
});
