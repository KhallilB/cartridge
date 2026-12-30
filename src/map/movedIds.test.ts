import { describe, expect, it } from "vitest";
import type { ProposalSummary } from "../ipc/types";
import { canIdsMove } from "./movedIds";

const saved = (at: number, payload: object, status = "committed") =>
  ({ status, expected_revision: at, patch_json: JSON.stringify(payload) }) as ProposalSummary;
const patches = [{ offset: 4, bytes: [1] }];
const bytes = (at: number, status?: string) => saved(at, { kind: "byte_patches", patches }, status);
const fields = { glow: { kind: "u8", value: 1 } };
const values = (at: number) =>
  saved(at, { kind: "byte_patches", patches, schema_id: "lamps", entity_id: "3", fields });
const undo = (at: number, target_revision: number) =>
  saved(at, { kind: "revert_to_revision", target_revision });

describe("whether an id read in version 4 can be someone else's in version 6", () => {
  it.each<[string, readonly ProposalSummary[], boolean]>([
    ["nothing was saved", [], false],
    ["values were changed", [values(4), values(5)], false],
    ["other bytes were changed", [bytes(5)], true],
    ["that still waits", [bytes(5, "pending")], false],
    ["that was before", [bytes(3)], false],
    ["that came later", [bytes(6)], false],
    ["a change to values was undone", [values(4), undo(5, 4)], false],
    ["other bytes from before were undone", [bytes(3), undo(4, 3)], true],
    [
      "it went back to a checkpoint",
      [saved(4, { kind: "checkpoint_rewind", checkpoint_id: "k" })],
      true,
    ],
    ["a saved one can't be read", [saved(4, { kind: "?" })], true],
  ])("%s", (_, proposals, said) => {
    expect(canIdsMove(proposals, 4, 6)).toBe(said);
  });
});
