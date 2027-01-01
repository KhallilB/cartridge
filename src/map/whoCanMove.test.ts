import { expect, it } from "vitest";
import type { Changes } from "../inspector/movedRecords";
import type { Next } from "../inspector/useUnsavedEdits";
import type { ProposalSummary } from "../ipc/types";
import type { MapMark } from "./look";
import { whoCanMove } from "./whoCanMove";

const HEAD = 5;
const patches = [{ offset: 4, bytes: [1] }];
const made = (id: string, at: number, payload: object, status = "pending") =>
  ({
    id,
    request_id: `r-${id}`,
    status,
    expected_revision: at,
    patch_json: JSON.stringify({ kind: "byte_patches", patches, ...payload }),
  }) as ProposalSummary;
const what_changes = "Authoring bundle (1 resource(s): Lamp)";
const fields = { glow: { kind: "u8", value: 1 } };
const all = [
  made("earlier", 3, { schema_id: "lamps", entity_id: "3", fields }, "committed"),
  made("deleted", 4, { what_changes }, "committed"),
  made("values", HEAD, { schema_id: "lamps", entity_id: "3", fields }),
  made("linked", HEAD, { what_changes }),
  made("own", HEAD, { what_changes }),
  made("undo", HEAD, { kind: "revert_to_revision", target_revision: 3 }),
];
const mark = {
  name: "MARA",
  record: { schema_id: "lamps", id: "3" },
  linked: { schema_id: "fuel", id: "0" },
} as MapMark;
const own = (op: "create" | "update" | "delete", schema_id: string): Changes =>
  new Map([["r-own", { op, schema_id, id: "9" }]]);
const NONE: Changes = new Map();

it.each<[string, Next, Changes, string | null]>([
  ["a change to values", { suggestion: "values" }, NONE, null],
  ["linked changes of an agent", { suggestion: "linked" }, NONE, "MARA"],
  ["your own delete of one of its kind", { suggestion: "own" }, own("delete", "lamps"), "MARA"],
  ["your own new record behind it", { suggestion: "own" }, own("create", "fuel"), "MARA"],
  ["your own delete of another kind", { suggestion: "own" }, own("delete", "rooms"), null],
  ["your own changed link", { suggestion: "own" }, own("update", "lamps"), null],
  ["what the inspector saves", { suggestion: "draft" }, NONE, null],
  ["an undo of a delete", { suggestion: "undo" }, NONE, "MARA"],
  ["going back to before a delete", { version: 4 }, NONE, "MARA"],
  ["going back to the same version", { version: HEAD }, NONE, null],
  ["a checkpoint", {}, NONE, "MARA"],
])("knows whether %s can put another in their place", (_, next, changes, said) => {
  const madeFor = { mapId: "deck", rev: HEAD, mark };
  expect(whoCanMove(madeFor, next, HEAD, all, changes)).toBe(said);
  expect(whoCanMove(null, next, HEAD, all, changes)).toBeNull();
});
