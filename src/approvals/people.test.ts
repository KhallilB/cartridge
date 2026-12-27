import { describe, expect, it } from "vitest";
import type { OutcomePlace, RecordRef } from "../outcome/model";
import { approveWords, byMap, inWords, peopleIn, personAt } from "./people";
import type { SuggestedRecord } from "./useSuggestedRecords";

interface Made {
  readonly map?: string;
  /** Where the change takes them, when that is another map. */
  readonly to?: string | null;
  readonly linked?: string;
  readonly changes?: number;
  readonly sharedBy?: readonly string[];
}
const ref = (key: string): RecordRef => {
  const [schema_id = "", id = ""] = key.split(":");
  return { schema_id, id };
};
/** Kinds with odd names, as nothing may go by them. */
function record(key: string, { map, to = map, linked, changes = 1, sharedBy }: Made = {}) {
  const { schema_id, id } = ref(key);
  const view = (id: string | null | undefined) => ({
    record: { schema_id, id: key, fields: {} },
    outcome:
      id === null
        ? null
        : {
            main: {},
            members: [],
            ...(id && { place: { map: ref(id), map_name: `The ${id}` } as OutcomePlace }),
            ...(linked && { linked: ref(linked) }),
          },
    ...(sharedBy && { shared: { text: "", records: sharedBy.map(ref) } }),
  });
  const preview = { schema_id, entity_id: id, before: view(map), after: view(to) };
  return { key, label: key, changeCount: changes, preview } as unknown as SuggestedRecord;
}
const listed = (records: readonly SuggestedRecord[]) =>
  peopleIn(records).map(({ records }) => records.map(({ key }) => key));

describe("The people in a suggestion", () => {
  it("counts a person and their trainer as one", () => {
    const records = [
      record("b:7"),
      record("a:1", { map: "m:1", linked: "b:7" }),
      record("a:2", { map: "m:1", linked: "b:8" }),
    ];
    expect(listed(records)).toEqual([["b:7", "a:1"], ["a:2"]]);
    expect(peopleIn(records).map(({ key }) => key)).toEqual(["a:1", "a:2"]);
    expect(approveWords(peopleIn(records), false)).toBe("Approve 2 people");
  });

  it("keeps the order the people come in, wherever what is behind them is", () => {
    const [one, two] = ["1", "2"].map((i) => record(`a:${i}`, { map: "m:1", linked: `b:${i}` }));
    expect(listed([record("b:2"), one, two] as SuggestedRecord[])).toEqual([
      ["a:1"],
      ["b:2", "a:2"],
    ]);
  });

  it("lists a shared trainer once", () => {
    const records = [
      record("a:1", { map: "m:1", linked: "b:7" }),
      record("a:2", { map: "m:2", linked: "b:7" }),
      record("b:7"),
    ];
    expect(listed(records)).toEqual([["a:1", "b:7"], ["a:2"]]);
    // It changes both, also when nothing else about the second does.
    const [first, second, shared] = records;
    const kept = [first, { ...second, changeCount: 0 }, shared] as SuggestedRecord[];
    expect(approveWords(peopleIn(kept), true)).toBe("Approve 2 people with edits");
  });

  it("leaves a record that belongs to nobody on its own", () => {
    const alone = [record("b:7"), record("c:1"), record("c:2"), record("c:3")];
    expect(listed(alone)).toEqual([["b:7"], ["c:1"], ["c:2"], ["c:3"]]);
    // One record that leads to another isn't someone on a map.
    expect(listed([record("c:1", { linked: "b:7" }), record("b:7")])).toHaveLength(2);
    expect(inWords(peopleIn(alone))).toBe("4 records");
  });

  it("says exactly what an approval changes", () => {
    const person = (i: number, changes = 1) => record(`a:${i}`, { map: "m:1", changes });
    const say = (records: SuggestedRecord[], edited = false) =>
      approveWords(peopleIn(records), edited);
    expect(say([])).toBe("Approve");
    expect(say([person(1)], true)).toBe("Approve with edits");
    expect(say([record("b:1"), record("b:2")])).toBe("Approve");
    expect(say([person(1), record("b:1")])).toBe("Approve");
    expect(say([person(1), person(2), person(3)], true)).toBe("Approve 3 people with edits");
    expect(say([person(1), person(2), record("b:1")])).toBe("Approve 2 people and 1 record");
    // Put back to what the game has, someone isn't changed any more.
    expect(say([person(1), person(2), person(3, 0)], true)).toBe("Approve 2 people with edits");
    expect(say([person(1), person(3, 0)], true)).toBe("Approve with edits");
  });

  it("goes by the map a change takes someone to, or where they were if it takes them away", () => {
    const people = peopleIn([
      record("a:1", { map: "m:1", to: "m:2" }),
      record("a:2", { map: "m:1", to: null }),
      record("a:3", { map: undefined, to: "m:3" }),
      record("b:1"),
      record("a:4", { map: "m:2" }),
    ]);
    const groups = byMap(people).map(({ name, people }) => [name, people.map(({ key }) => key)]);
    expect(groups).toEqual([
      ["The m:2", ["a:1", "a:4"]],
      ["The m:1", ["a:2"]],
      ["The m:3", ["a:3"]],
      ["Not on a map", ["b:1"]],
    ]);
    expect(approveWords(people, false)).toBe("Approve 4 people and 1 record");
  });

  it("starts with whoever is on the open map, also when that shares its people", () => {
    const people = peopleIn([
      record("a:1", { map: "m:1" }),
      record("a:2", { map: "m:2", sharedBy: ["m:2", "m:3", "x:9"] }),
    ]);
    const at = (mapId: string, person?: string) => personAt(people, { mapId, person })?.key;
    expect([at("2"), at("3"), at("9"), at("2", "a:1")]).toEqual(["a:2", "a:2", "a:1", "a:1"]);
  });
});
