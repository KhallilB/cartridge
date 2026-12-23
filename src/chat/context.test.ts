import { describe, expect, it } from "vitest";
import {
  type Attachment,
  activeMention,
  parseByteRange,
  splitPrompt,
  withContext,
} from "./context";

const knight: Attachment = {
  kind: "entity",
  schemaId: "enemies",
  schemaLabel: "Enemies",
  entityId: "2",
  label: "Clay Knight",
};

describe("activeMention", () => {
  it.each([
    ["@", 1, { start: 0, query: "" }],
    ["buff @clay kn", 13, { start: 5, query: "clay kn" }],
    ["mail me@example.com", 19, null],
    ["@clay\nnext line", 15, null],
    ["see @clay please", 9, { start: 4, query: "clay" }],
    ["no mention", 5, null],
  ])("reads %j at %i", (text, caret, want) => {
    expect(activeMention(text, caret)).toEqual(want);
  });
});

describe("parseByteRange", () => {
  it.each([
    ["0x1F0", 0x1f0, 0x1f0],
    ["0x1F0-0x1FF", 0x1f0, 0x1ff],
    ["1f0-200", 0x1f0, 0x200],
  ])("reads %s", (text, start, end) => {
    expect(parseByteRange(text, 0x1000)).toEqual({ kind: "bytes", start, end });
  });

  it.each(["", "bat", "0x2000", "0x20-0x10", "12"])("refuses %j", (text) => {
    expect(parseByteRange(text, 0x1000)).toBeNull();
  });
});

describe("prompt context", () => {
  it("names each attachment by the ids the agent's tools take", () => {
    const sent = withContext("Make it fair", [knight, { kind: "bytes", start: 16, end: 31 }]);
    expect(sent).toContain("schema_id=enemies entity_id=2");
    expect(sent).toContain("0x00000010-0x0000001F");
  });

  it("shows the user their own words back, with the attachments apart", () => {
    const attachments: Attachment[] = [knight, { kind: "bytes", start: 16, end: 31 }];
    expect(splitPrompt(withContext("Make it fair", attachments))).toEqual({
      text: "Make it fair",
      attachments: ["Enemies: Clay Knight", "Bytes 0x00000010-0x0000001F"],
    });
    expect(splitPrompt("plain")).toEqual({ text: "plain", attachments: [] });
  });
});
