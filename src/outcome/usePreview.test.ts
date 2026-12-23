// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RecordEdit } from "../approvals/model";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDescriptor } from "../ipc/types";
import { usePreview } from "./usePreview";

type Fields = Record<string, { kind: "u8"; value: number }>;
const u8 = (value: number) => ({ kind: "u8" as const, value });
const edit = (fields: Fields): readonly RecordEdit[] => [
  { schemaId: "packs", entityId: "0", fields },
];

const view = (fields: Fields) => ({
  record: { schema_id: "packs", id: "0", fields },
  names: {},
  limits: {},
  outcome: null,
});
const BEFORE: Fields = { size: u8(2), level_0: u8(5), level_1: u8(6) };
const reply = (after: Fields | null, error: string | null = null, rev = 3) => ({
  project_id: "p1",
  rev,
  records: [
    {
      schema_id: "packs",
      entity_id: "0",
      before: view(BEFORE),
      after: after && view(after),
      notes: [],
      error,
    },
  ],
});

const field = (name: string, member: number | null): FieldDescriptor => ({
  name,
  label: name,
  field_type: { kind: "u8" },
  constraints: { min: 0, max: 255, readonly: false },
  display: {
    short_label: null,
    group: null,
    member,
    names: null,
    picture: null,
    technical: false,
  },
});
const PACKS: readonly EntitySchema[] = [
  {
    id: "packs",
    label: "Packs",
    fields: [field("size", null), field("level_0", 0), field("level_1", 1)],
  },
];

/** Each question waits for its own answer, so answers can arrive in any order. */
function start(first: readonly RecordEdit[], schemas?: readonly EntitySchema[]) {
  const asked: { fields: Fields; answer: (v: unknown) => void; fail: (e: unknown) => void }[] = [];
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: (_name, params) =>
      new Promise((answer, fail) => {
        const [item] = params.edits as { fields: Fields }[];
        asked.push({ fields: item?.fields ?? {}, answer, fail });
      }),
  };
  const { result, rerender } = renderHook(
    ({ edits }) => usePreview(client, "p1", 3, edits, 80, schemas),
    { initialProps: { edits: first } },
  );
  const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
  return {
    asked,
    wait,
    state: () => result.current,
    after: () => {
      const state = result.current;
      return state.status === "ready" ? state.records[0]?.after?.record.fields : undefined;
    },
    change: (edits: readonly RecordEdit[]) => rerender({ edits }),
    answer: async (nth: number, value: unknown) => {
      asked[nth]?.answer(value);
      await wait(0);
    },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("usePreview", () => {
  it("ignores an answer to an older edit that arrives late", async () => {
    const p = start(edit({ level_0: u8(10) }));
    expect(p.state().status).toBe("loading");
    await p.wait(80);
    p.change(edit({ level_0: u8(20) }));
    await p.wait(80);
    expect(p.asked).toHaveLength(2);

    await p.answer(1, reply({ ...BEFORE, level_0: u8(20) }));
    await p.answer(0, reply({ ...BEFORE, level_0: u8(10) }));
    expect(p.after()?.level_0).toEqual(u8(20));
    expect(p.state()).toMatchObject({ status: "ready", updating: false });
  });

  it("asks once after a burst of changes", async () => {
    const p = start(edit({ level_0: u8(1) }));
    for (const level of [10, 11, 12]) {
      await p.wait(40);
      p.change(edit({ level_0: u8(level) }));
    }
    await p.wait(79);
    expect(p.asked).toHaveLength(0);
    await p.wait(1);
    expect(p.asked.map(({ fields }) => fields)).toEqual([{ level_0: u8(12) }]);

    // The same edits in a new array are not a new question.
    p.change(edit({ level_0: u8(12) }));
    await p.wait(200);
    expect(p.asked).toHaveLength(1);
  });

  it("keeps the last good After through a newer question, a refusal and a failure", async () => {
    const good = { ...BEFORE, level_0: u8(10) };
    const p = start(edit({ level_0: u8(10) }));
    await p.wait(80);
    await p.answer(0, reply(good));

    p.change(edit({ level_0: u8(200) }));
    expect(p.state()).toMatchObject({ status: "ready", updating: true });
    expect(p.after()).toEqual(good);

    await p.wait(80);
    await p.answer(1, reply(null, "Level: must be 1 to 100"));
    expect(p.after()).toEqual(good);
    expect(p.state()).toMatchObject({
      updating: false,
      records: [{ error: "Level: must be 1 to 100" }],
    });

    p.change(edit({ level_0: u8(11) }));
    await p.wait(80);
    p.asked[2]?.fail({ code: "IO", message: "The game file can't be read" });
    await p.wait(0);
    expect(p.state()).toMatchObject({
      status: "failed",
      message: "The game file can't be read",
      last: [{ after: { record: { fields: good } } }],
    });
  });

  it("forgets the last After once nothing is changed", async () => {
    const p = start(edit({ level_0: u8(10) }));
    await p.wait(80);
    await p.answer(0, reply({ ...BEFORE, level_0: u8(10) }));
    p.change([]);
    expect(p.state()).toMatchObject({ status: "ready", records: [] });
    p.change(edit({ level_0: u8(30) }));
    expect(p.state().status).toBe("loading");
  });

  it("refuses an answer about another version", async () => {
    const p = start(edit({ level_0: u8(10) }));
    await p.wait(80);
    await p.answer(0, reply(BEFORE, null, 2));
    expect(p.state()).toMatchObject({ status: "failed", last: null });
  });

  it("leaves out edits to a member that another edit removes", async () => {
    const both = { size: u8(1), level_0: u8(9), level_1: u8(60) };
    const p = start(edit(both), PACKS);
    await p.wait(80);
    await p.answer(0, reply(null, "Pack 2 level: the pack has only 1"));
    // Without its member edits, the record shows which members are left.
    await p.answer(1, reply({ size: u8(1), level_0: u8(5) }));
    await p.answer(2, reply({ size: u8(1), level_0: u8(9) }));

    expect(p.asked.map(({ fields: sent }) => sent)).toEqual([
      both,
      { size: u8(1) },
      { size: u8(1), level_0: u8(9) },
    ]);
    expect(p.after()).toEqual({ size: u8(1), level_0: u8(9) });
  });

  it("gives the reason that still stands without the removed member", async () => {
    const p = start(edit({ size: u8(0), level_1: u8(60) }), PACKS);
    await p.wait(80);
    await p.answer(0, reply(null, "Pack 2 level: the pack has only 0"));
    await p.answer(1, reply(null, "Size: must be at least 1"));
    expect(p.asked).toHaveLength(2);
    expect(p.state()).toMatchObject({ records: [{ error: "Size: must be at least 1" }] });
  });
});
