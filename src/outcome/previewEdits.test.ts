import { expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { createFakeStudio } from "../testing/fakeStudio";
import { previewEdits } from "./usePreview";

const person = { schemaId: "people", entityId: "lower:1" };
const now = [{ ...person, fields: {} }];
const moved = [{ ...person, fields: { x: { kind: "u8", value: 5 } as const } }];

function start(wrong?: unknown) {
  const { client } = createFakeStudio();
  let isWrong = wrong !== undefined;
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    const reply = isWrong ? wrong : await client.invokeCommand(name, params);
    isWrong = false;
    return reply;
  });
  return { invokeCommand, client: { ...client, invokeCommand } as StudioClient };
}

it("asks once what is there now, and again for a new version", async () => {
  const { client, invokeCommand } = start();
  const ask = (rev: number) => previewEdits(client, "fake-dungeon", rev, now);
  const [first, second] = await Promise.all([ask(0), ask(0)]);
  expect(second).toEqual(first);
  expect(await ask(0)).toEqual(first);
  expect(invokeCommand).toHaveBeenCalledTimes(1);
  await ask(1).catch(() => {});
  expect(invokeCommand).toHaveBeenCalledTimes(2);
});

it("always asks about a change", async () => {
  const { client, invokeCommand } = start();
  await previewEdits(client, "fake-dungeon", 0, moved);
  await previewEdits(client, "fake-dungeon", 0, moved);
  expect(invokeCommand).toHaveBeenCalledTimes(2);
});

it("asks again after an answer that can't be used", async () => {
  const { client, invokeCommand } = start({ nothing: "here" });
  await expect(previewEdits(client, "fake-dungeon", 0, now)).rejects.toMatchObject({
    code: "INVALID_RESPONSE",
  });
  expect(await previewEdits(client, "fake-dungeon", 0, now)).toHaveLength(1);
  expect(invokeCommand).toHaveBeenCalledTimes(2);
});

it("asks again about what never came, but not over and over", async () => {
  vi.useFakeTimers();
  try {
    const invokeCommand = vi.fn(() => new Promise(() => {}));
    const client = { ...createFakeStudio().client, invokeCommand } as unknown as StudioClient;
    const ask = () => void previewEdits(client, "fake-dungeon", 0, now);
    ask();
    vi.advanceTimersByTime(29_000);
    ask();
    expect(invokeCommand).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1_000);
    ask();
    ask();
    expect(invokeCommand).toHaveBeenCalledTimes(2);
  } finally {
    vi.useRealTimers();
  }
});

it("keeps a newer answer when an older question fails late", async () => {
  vi.useFakeTimers();
  try {
    let fail = (_: unknown) => {};
    const invokeCommand = vi.fn(
      () =>
        new Promise((_, reject) => {
          fail = reject;
        }),
    );
    const client = { ...createFakeStudio().client, invokeCommand } as unknown as StudioClient;
    const ask = () => previewEdits(client, "fake-dungeon", 0, now).catch(() => {});
    const first = ask();
    const failFirst = fail;
    vi.advanceTimersByTime(30_000);
    void ask();
    failFirst({ code: "INTERNAL", message: "No" });
    await first;
    void ask();
    expect(invokeCommand).toHaveBeenCalledTimes(2);
  } finally {
    vi.useRealTimers();
  }
});

it("asks for each project by itself", async () => {
  const { client, invokeCommand } = start();
  await previewEdits(client, "fake-dungeon", 0, now);
  // The made-up game answers for its own project, whichever was asked for.
  await expect(previewEdits(client, "other", 0, now)).rejects.toMatchObject({
    code: "INVALID_RESPONSE",
  });
  expect(invokeCommand).toHaveBeenCalledTimes(2);
});

it("keeps the twenty newest answers", async () => {
  const { client, invokeCommand } = start();
  const edit = (schemaId: string, id: number) => ({ schemaId, entityId: `${id}`, fields: {} });
  const enemies = [0, 1, 2, 3, 4].map((id) => edit("enemies", id));
  const pairs = enemies.flatMap((enemy) => [0, 1, 2].map((id) => [enemy, edit("rooms", id)]));
  const others = [...pairs, ...enemies.map((enemy) => [enemy])];
  await previewEdits(client, "fake-dungeon", 0, now);
  for (const edits of others.slice(0, 19)) await previewEdits(client, "fake-dungeon", 0, edits);
  await previewEdits(client, "fake-dungeon", 0, now);
  expect(invokeCommand).toHaveBeenCalledTimes(20);
  await previewEdits(client, "fake-dungeon", 0, others[19] ?? []);
  await previewEdits(client, "fake-dungeon", 0, now);
  expect(invokeCommand).toHaveBeenCalledTimes(22);
});
