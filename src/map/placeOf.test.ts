import { describe, expect, it } from "vitest";
import type { StudioClient } from "../ipc/client";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { placeOf } from "./placeOf";

type Reply = { project_id: string; rev: number; look: { map: { id: string }; rows: string[] } };

/** Where the lower map is, once `change` had its way with the answer about it. */
async function placeWith(change: (reply: Reply) => unknown) {
  const { client } = createFakeStudio();
  const invokeCommand: StudioClient["invokeCommand"] = async (name, params) =>
    change(structuredClone(await client.invokeCommand(name, params)) as Reply);
  const focus = { schemaId: "maps", entityId: "lower", summary: "", square: null, seq: 1 };
  return placeOf({ ...client, invokeCommand }, FAKE_PROJECT_ID, 0, focus as never);
}

describe("placeOf", () => {
  it("finds a map by one of its squares", async () => {
    let rows: string[] = [];
    const place = await placeWith((reply) => {
      rows = reply.look.rows;
      return reply;
    });
    expect(rows.map((row) => row.length)).toEqual([1]);
    expect(place).toEqual({ mapId: "lower", key: null, square: null });
  });

  it.each<[string, (reply: Reply) => unknown]>([
    ["nothing", () => null],
    ["no look", (reply) => ({ ...reply, look: null })],
    ["another project", (reply) => ({ ...reply, project_id: "other" })],
    ["another version", (reply) => ({ ...reply, rev: 7 })],
    [
      "another map",
      (reply) => ({ ...reply, look: { ...reply.look, map: { schema_id: "maps", id: "hold" } } }),
    ],
    [
      "more than was asked for",
      (reply) => ({ ...reply, look: { ...reply.look, rows: ["..", ".."] } }),
    ],
  ])("finds no place in an answer with %s", async (_, change) => {
    expect(await placeWith(change)).toBeNull();
  });
});
