import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { type Rank, askAs } from "./suggestionPreviews";

type Edit = { schema_id: string; entity_id: string };
beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** Answers each question only when told to, or refuses it. */
function start() {
  const asked: string[] = [];
  const late: ((isFine: boolean) => void)[] = [];
  const invokeCommand = (_name: string, { project_id, rev, edits }: Record<string, unknown>) => {
    asked.push((edits as Edit[]).map(({ entity_id }) => entity_id).join("+"));
    const view = { record: { schema_id: "lamps", id: "", fields: {} }, names: {}, limits: {} };
    const records = (edits as Edit[]).map(({ schema_id, entity_id }) => {
      const before = { ...view, record: { ...view.record, id: entity_id }, outcome: null };
      return { schema_id, entity_id, before, after: before, notes: [], error: null };
    });
    return new Promise((pass, fail) =>
      late.push((isFine) => (isFine ? pass({ project_id, rev, records }) : fail({ code: "X" }))),
    );
  };
  const client = { invokeCommand } as unknown as StudioClient;
  const got: string[] = [];
  const ask = (rank: Rank, ids: string, isWanted = () => true, rev = 1) => {
    const edits = ids.split("+").map((entityId) => ({ schemaId: "lamps", entityId, fields: {} }));
    askAs(rank)(client, "p", rev, edits, {}, isWanted).then(
      (records) => got.push(records.map(({ entity_id }) => entity_id).join("+")),
      () => got.push(`no ${ids}`),
    );
  };
  const come = async (i: number, isFine = true) => {
    late[i]?.(isFine);
    await vi.advanceTimersByTimeAsync(0);
  };
  return { asked, got, ask, come };
}

describe("what suggestions do, asked one at a time", () => {
  it("is one answer for everyone who asks the same, in the order each has the records", async () => {
    const { asked, got, ask, come } = start();
    ask("card", "a+b");
    ask("map", "b+a");
    await come(0);
    ask("edited", "a+b");
    await come(0);
    expect(asked).toEqual(["a+b"]);
    expect(got.sort()).toEqual(["a+b", "a+b", "b+a"]);
    // Another version is another question.
    ask("card", "a+b", undefined, 2);
    expect(asked).toHaveLength(2);
  });

  it("is first what was just edited, then the map, then the cards in their order", async () => {
    const { asked, ask, come } = start();
    ask("card", "a");
    ask("card", "b");
    ask("card", "c");
    ask("map", "m");
    ask("edited", "e");
    for (const i of [0, 1, 2, 3, 4]) await come(i);
    expect(asked).toEqual(["a", "e", "m", "b", "c"]);
  });

  it("leaves out what nobody waits for by its turn", async () => {
    const { asked, ask, come } = start();
    ask("card", "a");
    let isOpen = true;
    ask("card", "b", () => isOpen);
    ask("card", "c", () => isOpen);
    ask("map", "c");
    isOpen = false;
    await come(0);
    await come(1);
    expect(asked).toEqual(["a", "c"]);
  });

  it("asks again for one that failed, and goes on with the next", async () => {
    const { asked, got, ask, come } = start();
    ask("card", "x");
    // Both still wait for their turn when it is asked.
    ask("card", "a");
    ask("map", "a");
    ask("card", "b");
    await come(0);
    await come(1, false);
    expect(got).toEqual(["x", "no a", "no a"]);
    ask("card", "a");
    await come(2);
    await come(3);
    expect(asked).toEqual(["x", "a", "b", "a"]);
    expect(got.slice(3)).toEqual(["b", "a"]);
  });
});
