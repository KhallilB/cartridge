import { describe, expect, it } from "vitest";
import type { EntityResource, ProposalSummary } from "../ipc/types";
import { type Change, canBeAnother } from "./movedRecords";

const saved = (id: string, at: number, payload: object, status = "committed") =>
  ({ id, status, expected_revision: at, patch_json: JSON.stringify(payload) }) as ProposalSummary;
const patches = [{ offset: 4, bytes: [1] }];
const bundle = (id: string, at: number, status?: string) =>
  saved(
    id,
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
const own = (op: EntityResource["op"], schema_id = "lamps") =>
  new Map<string, Change>([["b", { op, schema_id, id: "9" }]]);
const NONE = new Map<string, Change>();

describe("whether an id of lamps read in version 4 can be another lamp now", () => {
  it.each<[string, readonly ProposalSummary[], ReadonlyMap<string, Change>, boolean]>([
    ["nothing was saved since", [], NONE, false],
    ["values were changed", [edit(4)], NONE, false],
    ["your own suggestion deleted a lamp", [bundle("b", 5)], own("delete"), true],
    ["your own suggestion made a lamp", [bundle("b", 5)], own("create"), true],
    ["your own suggestion changed one", [bundle("b", 5)], own("update"), false],
    ["your own suggestion deleted a room", [bundle("b", 5)], own("delete", "rooms"), false],
    ["someone's linked changes were saved", [bundle("b", 5)], NONE, true],
    ["they wait", [bundle("b", 5, "pending")], NONE, false],
    ["they were saved before", [bundle("b", 3)], NONE, false],
    ["a change of values was undone", [edit(4), undo(5, 4)], NONE, false],
    ["a delete from before was undone", [bundle("b", 3), undo(4, 3)], own("delete"), true],
    ["that undo was undone", [bundle("b", 2), undo(3, 2), undo(4, 3)], own("delete"), true],
    [
      "it went back to a checkpoint",
      [saved("c", 4, { kind: "checkpoint_rewind", checkpoint_id: "k" })],
      NONE,
      true,
    ],
  ])("%s", (_, proposals, changes, said) => {
    expect(canBeAnother("lamps", 4, proposals, changes)).toBe(said);
  });
});
