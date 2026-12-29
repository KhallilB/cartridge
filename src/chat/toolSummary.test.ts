import { describe, expect, it } from "vitest";
import type { EntitySchema } from "../ipc/types";
import type { ChatItem } from "./model";
import { summarizeTools } from "./toolSummary";

type Tool = Extract<ChatItem, { kind: "tool" }>;
const SCHEMAS: readonly EntitySchema[] = [{ id: "enemies", label: "Enemies", fields: [] }];
const call = (tool: string, result: unknown, status: Tool["status"] = "completed"): Tool => ({
  kind: "tool",
  id: `${tool}-${JSON.stringify(result)}`,
  tool,
  status,
  message: null,
  result,
});
const record = (id: string) => ({ record: { schema_id: "enemies", id, fields: {} } });

describe("summarizeTools", () => {
  it.each([
    ["one record", [call("entity_get", record("1"))], "Read 1 record in Enemies"],
    [
      "records over several calls",
      [
        call("entity_get", record("1")),
        call("entity_get_batch", { records: [record("2").record, record("3").record] }),
      ],
      "Read 3 records in Enemies",
    ],
    [
      "a search",
      [call("entity_search", { schema_id: "enemies", total: 5, items: [] })],
      "Searched Enemies, 5 found",
    ],
    ["a running call", [call("entity_get", undefined, "started")], "Reading records…"],
    ["a running preview", [call("change_preview", undefined, "started")], "Checking a change…"],
    [
      "a preview and what came of it",
      [
        call("change_preview", { records: [{ schema_id: "enemies", entity_id: "1" }] }),
        call("entity_batch_propose", { id: "prop-1" }),
      ],
      "Checked a change · Suggested a change",
    ],
    [
      "work without records",
      [call("rom_read_region", {}), call("changes_propose", {}), call("proposal_get", {})],
      "Looked inside the game · Suggested a change · Checked a suggestion",
    ],
    [
      "playing and going back",
      [
        call("emu_reload_latest", {}),
        call("emu_input", {}),
        call("emu_capture_frame", {}),
        call("scenario_run", {}),
        call("changes_revert_propose", {}),
        call("ui_navigate", {}),
      ],
      "Started the latest version · Pressed buttons · Looked at the game · Ran a scenario · Suggested going back · Showed a panel",
    ],
    ["an unfamiliar command", [call("tile_paint", {})], "Tile paint"],
    [
      "a mix",
      [
        call("entity_search", { schema_id: "enemies", total: 5, items: [] }),
        call("entity_get", record("1")),
      ],
      "Searched Enemies, 5 found · Read 1 record in Enemies",
    ],
  ])("describes %s", (_name, tools, want) => {
    expect(summarizeTools(tools, SCHEMAS)).toBe(want);
  });

  it("says when part of the work failed", () => {
    const tools = [call("entity_get", record("1")), call("entity_get", undefined, "error")];
    expect(summarizeTools(tools, SCHEMAS)).toBe("Read 1 record in Enemies · 1 failed");
  });

  it("claims nothing for a call whose end never arrived", () => {
    const tools = [
      call("entity_get", record("1")),
      call("entity_batch_propose", undefined, "unconfirmed"),
    ];
    expect(summarizeTools(tools, SCHEMAS)).toBe("Read 1 record in Enemies · 1 unconfirmed");
  });
});
