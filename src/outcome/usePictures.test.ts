// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { pictureClient, pictureReply, stubDrawing } from "../testing/fakePictures";
import { parsePictures, usePictures } from "./usePictures";

beforeEach(() => void stubDrawing());
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("rejects a reply that is cut short or has bytes left over", () => {
  const reply = pictureReply([2, 0, 1]);
  const parsed = parsePictures(reply, [7, 8, 9]);
  if (!parsed.ok) throw new Error(parsed.error);
  expect([...parsed.value].map(([id, { width, height }]) => [id, width, height])).toEqual([
    [7, 2, 1],
    [9, 1, 1],
  ]);
  expect([...(parsed.value.get(9)?.data ?? [])]).toEqual([1, 0, 0, 255]);

  // In a header, in the dots, and by a whole picture.
  for (const end of [2, reply.byteLength - 1, reply.byteLength - 8])
    expect(parsePictures(reply.slice(0, end), [7, 8, 9]).ok).toBe(false);
  expect(parsePictures(reply, [7, 8]).ok).toBe(false);
  expect(parsePictures(new Uint8Array([...new Uint8Array(reply), 0]).buffer, [7, 8, 9]).ok).toBe(
    false,
  );
});

it("copies nothing from a reply that turns out to be broken", () => {
  const cut = pictureReply([2, 1, 1]).slice(0, -1);
  const copy = vi.spyOn(cut, "slice");
  expect(parsePictures(cut, [7, 8, 9]).ok).toBe(false);
  expect(copy).not.toHaveBeenCalled();
});

/** Reads these through the hook, and gives each one's width once all are in. */
async function read(client: StudioClient, rev: number, ids: readonly number[], set = "badges") {
  const { result, unmount } = renderHook(() => usePictures(client, "p1", rev, set, ids));
  await waitFor(() => expect(result.current.size).toBe(ids.length));
  unmount();
  return ids.map((id) => result.current.get(id)?.width ?? null);
}
const range = (start: number, count: number) => Array.from({ length: count }, (_, i) => start + i);

it("asks once for pictures it already has", async () => {
  const { client, pictures } = pictureClient((id) => (id === 5 ? 0 : 1));
  const asked = () => pictures.mock.calls.map(([{ rev, set, ids }]) => [rev, set, ids]);

  // Both at once share a call, and one that can't be read isn't asked for again.
  expect(await Promise.all([read(client, 2, [3, 5]), read(client, 2, [4, 3])])).toEqual([
    [1, null],
    [1, 1],
  ]);
  expect(await read(client, 2, [3, 4, 5])).toEqual([1, 1, null]);
  expect(asked()).toEqual([[2, "badges", [3, 5, 4]]]);

  await read(client, 3, [3]);
  await read(client, 2, [3], "beasts");
  expect(asked().slice(1)).toEqual([
    [3, "badges", [3]],
    [2, "beasts", [3]],
  ]);

  // It keeps 256, and lets go of the ones used longest ago. A call holds at most 128.
  pictures.mockClear();
  await read(client, 4, range(0, 255));
  await read(client, 4, [0]);
  await read(client, 4, [255, 256]);
  expect(asked().map(([, , ids]) => (ids as number[]).length)).toEqual([128, 127, 2]);
  pictures.mockClear();
  await read(client, 4, [0, 256]);
  expect(asked()).toEqual([]);
  await read(client, 4, [1]);
  expect(asked()).toEqual([[4, "badges", [1]]]);
});

it("asks again after a call that failed", async () => {
  const { client, pictures } = pictureClient(() => 1);
  pictures.mockRejectedValueOnce({ code: "INTERNAL", message: "busy" });
  expect(await read(client, 2, [3])).toEqual([null]);
  expect(await read(client, 2, [3])).toEqual([1]);
});

it("keeps the last version's picture until the new one is read", async () => {
  const { client } = pictureClient((_, rev) => rev);
  const { result, rerender } = renderHook(
    ({ rev, id }) => usePictures(client, "p1", rev, "badges", [id]).get(id)?.width,
    { initialProps: { rev: 1, id: 3 } },
  );
  await waitFor(() => expect(result.current).toBe(1));
  rerender({ rev: 2, id: 3 });
  expect(result.current).toBe(1);
  await waitFor(() => expect(result.current).toBe(2));
  // Another picture is never shown in its place.
  rerender({ rev: 2, id: 4 });
  expect(result.current).toBeUndefined();
});

it("ignores an old reply that arrives after a newer one", async () => {
  const { client, pictures } = pictureClient(() => 1);
  let replyLate = (_: ArrayBuffer) => {};
  pictures.mockReturnValueOnce(
    new Promise((resolve) => {
      replyLate = resolve;
    }),
  );
  const { result, rerender } = renderHook(
    ({ rev }) => usePictures(client, "p1", rev, "badges", [3]).get(3),
    { initialProps: { rev: 1 } },
  );
  await waitFor(() => expect(pictures).toHaveBeenCalledTimes(1));
  // A failed read isn't kept, so nothing else would cover up the old picture.
  pictures.mockRejectedValueOnce({ code: "INTERNAL", message: "busy" });
  rerender({ rev: 2 });
  await waitFor(() => expect(result.current).toBeNull());
  await act(async () => replyLate(pictureReply([1])));
  expect(result.current).toBeNull();
});
