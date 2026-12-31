// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { StudioClient } from "../ipc/client";
import { useRefSource } from "./RefSource";

afterEach(cleanup);

type Params = Readonly<Record<string, unknown>>;
type Label = string | null;

/** Holds every search until `answer` is called. A null label finds nothing. */
function heldClient() {
  const asked: { id: string; resolve: (label: Label) => void; fail: () => void }[] = [];
  const invokeCommand = (_: string, params: Params) =>
    new Promise((resolve, reject) => {
      const id = String(params.query);
      const answer = (label: Label) => {
        const items = label === null ? [] : [{ id, label }];
        const page = { total: items.length, offset: 0, truncated: false, next_offset: null };
        const { project_id, rev, schema_id, limit } = params;
        resolve({ project_id, rev, schema_id, limit, items, ...page });
      };
      asked.push({ id, resolve: answer, fail: () => reject(new Error("no")) });
    });
  return {
    client: { mode: "tauri", invokeCommand } as unknown as StudioClient,
    asked,
    ids: () => asked.map(({ id }) => id),
    /** Each answer gets its own render. */
    answer: (at: number, label: Label) => act(async () => asked[at]?.resolve(label)),
    fail: (at: number) => act(async () => asked[at]?.fail()),
  };
}

function setup(ids: readonly string[], strict = false) {
  const server = heldClient();
  const props = (
    ids: readonly string[],
    over: Partial<Parameters<typeof useRefSource>[0]> = {},
  ) => ({
    ...{ client: server.client, projectId: "p1", rev: 3 },
    refs: ids.map((id) => ({ schema_id: "rooms", id })),
    ...over,
  });
  const { result, rerender } = renderHook(useRefSource, {
    initialProps: props(ids),
    ...(strict ? { wrapper: StrictMode } : {}),
  });
  const name = (id: string) => result.current?.nameOf("rooms", id);
  return { ...server, props, rerender, name };
}

describe("useRefSource", () => {
  it("looks each record up once, however the answers arrive", async () => {
    const { ids, answer, name, rerender, props } = setup(["a", "b", "c", "b"]);
    expect(ids()).toEqual(["a", "b", "c"]);
    await answer(1, "Attic");
    rerender(props(["a", "b", "c", "d"]));
    expect(ids()).toEqual(["a", "b", "c", "d"]);
    await answer(3, "Den");
    await answer(0, "Annex");
    await answer(2, "Cellar");
    expect(["a", "b", "c", "d"].map(name)).toEqual(["Annex", "Attic", "Cellar", "Den"]);
    expect(ids()).toEqual(["a", "b", "c", "d"]);
  });

  it("doesn't ask again for a record that wasn't found or couldn't be read", async () => {
    const { ids, answer, fail, name } = setup(["a", "b", "c"]);
    await answer(0, null);
    await fail(1);
    await answer(2, "Cellar");
    expect(["a", "b", "c"].map(name)).toEqual([undefined, undefined, "Cellar"]);
    expect(ids()).toEqual(["a", "b", "c"]);
  });

  it.each(["version", "project", "client"])(
    "looks names up again after a new %s, and drops what the old one still says",
    async (what) => {
      const old = setup(["a", "b"]);
      const next = what === "client" ? heldClient() : old;
      await old.answer(0, "Old annex");
      const before = next.asked.length;
      const over = { version: { rev: 4 }, project: { projectId: "p2" } }[what];
      old.rerender(old.props(["a", "b"], over ?? { client: next.client }));
      expect(old.name("a")).toBeUndefined();
      expect(next.ids().slice(before)).toEqual(["a", "b"]);
      await next.answer(before, "New annex");
      await old.answer(1, "Old attic");
      expect(["a", "b"].map(old.name)).toEqual(["New annex", undefined]);
      await next.answer(before + 1, "New attic");
      expect(["a", "b"].map(old.name)).toEqual(["New annex", "New attic"]);
    },
  );

  it("finds the names when React runs effects twice", async () => {
    const { asked, ids, answer, name } = setup(["a", "b"], true);
    const started = asked.length;
    for (let at = 0; at < started; at++) await answer(at, `Room ${asked[at]?.id}`);
    expect(["a", "b"].map(name)).toEqual(["Room a", "Room b"]);
    expect(ids()).toEqual(["a", "b", "a", "b"]);
  });
});
