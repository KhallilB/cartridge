import { describe, expect, it, vi } from "vitest";
import type { EntityResource, ProposalSummary } from "../ipc/types";
import { type Change, canBeAnother } from "./movedRecords";

const saved = (id: string, at: number, payload: object, status = "committed") =>
  ({
    id: `prop-${id}`,
    request_id: id,
    status,
    expected_revision: at,
    patch_json: JSON.stringify(payload),
  }) as ProposalSummary;
const patches = [{ offset: 4, bytes: [1] }];
const bundle = (at: number, status?: string) =>
  saved(
    "b",
    at,
    { kind: "byte_patches", patches, what_changes: "Authoring bundle (1 resource(s): Lamp)" },
    status,
  );
const edit = (at: number) =>
  saved(`e${at}`, at, {
    kind: "byte_patches",
    patches,
    schema_id: "lamps",
    entity_id: "3",
    fields: { glow: { kind: "u8", value: 1 } },
  });
const undo = (at: number, target_revision: number) =>
  saved(`u${at}`, at, { kind: "revert_to_revision", target_revision });
const pin = (at: number) => saved(`p${at}`, at, { kind: "checkpoint_pin", rev: at, label: "A" });
const own = (op: EntityResource["op"], schema_id = "lamps") =>
  new Map<string, Change>([["b", { op, schema_id, id: "9" }]]);
const NONE = new Map<string, Change>();

describe("whether an id of lamps read in version 4 can be another lamp now", () => {
  it.each<[string, number, readonly ProposalSummary[], ReadonlyMap<string, Change>, boolean]>([
    ["nothing was saved since", 4, [bundle(3), bundle(4, "pending"), pin(4)], NONE, false],
    ["values were changed", 6, [edit(4), edit(5)], NONE, false],
    ["and a checkpoint was named", 5, [pin(4), edit(4)], NONE, false],
    ["a version has nothing behind it", 6, [edit(4)], NONE, true],
    ["and it only has a named checkpoint", 5, [pin(4)], NONE, true],
    ["your own suggestion deleted a lamp", 5, [bundle(4)], own("delete"), true],
    ["your own suggestion made a lamp", 5, [bundle(4)], own("create"), true],
    ["your own suggestion changed one", 5, [bundle(4)], own("update"), false],
    ["your own suggestion deleted a room", 5, [bundle(4)], own("delete", "rooms"), false],
    ["someone's linked changes were saved", 5, [bundle(4)], NONE, true],
    [
      "bytes were changed, which can be anything",
      5,
      [saved("x", 4, { kind: "byte_patches", patches })],
      NONE,
      true,
    ],
    ["a change of values was undone", 6, [edit(4), undo(5, 4)], NONE, false],
    ["one from before was undone", 5, [edit(3), undo(4, 3)], NONE, false],
    ["a delete from before was undone", 5, [bundle(3), undo(4, 3)], own("delete"), true],
    ["that undo was undone", 5, [bundle(2), undo(3, 2), undo(4, 3)], own("delete"), true],
    ["a version with nothing behind it was undone", 5, [undo(4, 3)], NONE, true],
    [
      "it was undone over and over",
      60,
      Array.from({ length: 60 }, (_, at) => (at % 2 ? undo(at, at - 1) : edit(at))),
      NONE,
      false,
    ],
  ])("%s", (_, head, proposals, changes, said) => {
    expect(canBeAnother("lamps", 4, head, proposals, changes)).toBe(said);
  });
});

it("reads each version at most once, however often it was undone", () => {
  const count = 400;
  const edits = Array.from({ length: count }, (_, at) => edit(at));
  const undos = Array.from({ length: count }, (_, i) => undo(count + i, count - 1 - i));
  const parse = vi.spyOn(JSON, "parse");
  expect(canBeAnother("lamps", 0, 2 * count, [...edits, ...undos], NONE)).toBe(false);
  const read = parse.mock.calls.map(([text]) => text);
  parse.mockRestore();
  expect(read.length).toBeLessThanOrEqual(2 * count);
});
