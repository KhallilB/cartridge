import { describe, expect, it } from "vitest";
import type { StudioEvent } from "../ipc/types";
import { lastReadOn } from "./agentReads";
import type { MapLook, MapMark } from "./look";

const mark = (id: string): MapMark => ({
  kind: "person",
  name: id,
  x: 1,
  y: 1,
  record: { schema_id: "people", id },
  leads_to: null,
  note: null,
});
const look: MapLook = {
  map: { schema_id: "maps", id: "deck" },
  name: "Deck",
  width: 4,
  height: 4,
  rows: Array(4).fill("...."),
  marks: [mark("1"), mark("2"), { ...mark("3"), kind: "sign", record: undefined }],
};

const call = (tool: string, result: unknown, status = "completed") =>
  ["agent.tool_call", { turn_id: "t", call_id: "c", tool, status, result }] as const;
const record = (id: string, schema_id = "people") => ({ schema_id, id, fields: {} });
const get = (id: string, status?: string) => call("entity_get", { record: record(id) }, status);
const many = (...ids: string[]) =>
  call("entity_get_batch", { records: ids.map((id) => record(id)) });
const focus = (entity_type: string, entity_id: string, at: object = {}, status?: string) => {
  const payload = { entity_type, entity_id, summary: "", ...at };
  return call("agent_focus", { kind: "agent.focus", payload }, status);
};
const prompt = ["agent.prompt", { turn_id: "t", text: "Who is here?" }] as const;
const said = (done: boolean) => ["agent.message", { turn_id: "t", delta: "Hm", done }] as const;

const last = (...list: (readonly [string, unknown])[]) => {
  const activity = list.map(
    ([kind, payload], i): StudioEvent => ({
      seq: i + 1,
      project_id: "p1",
      kind,
      payload,
      timestamp_ms: 0,
    }),
  );
  const found = lastReadOn(look, activity);
  return found?.square ?? found?.key ?? null;
};

describe("What the agent read last on a map", () => {
  it.each([
    ["the last one", [prompt, get("1"), get("2")], "people#2"],
    ["the last of several that is on it", [prompt, many("1", "2", "9")], "people#2"],
    ["the one before, after something elsewhere", [prompt, get("1"), get("9")], "people#1"],
    ["only what has finished", [prompt, get("1"), get("2", "started")], "people#1"],
    ["nothing that failed", [prompt, get("1", "error")], null],
    ["who it pointed to", [prompt, get("1"), focus("people", "2")], "people#2"],
    ["not who it failed to", [prompt, get("1"), focus("people", "2", {}, "error")], "people#1"],
    ["a square of this map", [prompt, focus("maps", "deck", { x: 2, y: 3 })], { x: 2, y: 3 }],
    [
      "not a square that isn't on it",
      [prompt, get("1"), focus("maps", "deck", { x: 4, y: 0 })],
      "people#1",
    ],
    ["not a square of another map", [prompt, focus("maps", "hold", { x: 2, y: 3 })], null],
    ["not the map as a whole", [prompt, get("1"), focus("maps", "deck")], "people#1"],
    ["still, while it writes", [prompt, get("1"), said(false)], "people#1"],
    ["nothing once it has answered", [prompt, get("1"), said(true)], null],
    ["nothing from before a message", [get("1"), prompt], null],
    [
      "nothing it can't make sense of",
      [prompt, call("entity_get", "?"), call("agent_focus", 7)],
      null,
    ],
  ] as const)("is %s", (_, events, expected) => {
    expect(last(...events)).toEqual(expected);
  });
});
