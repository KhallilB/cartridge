import { describe, expect, it } from "vitest";
import type { FieldType, FieldValue } from "../ipc/types";
import { type RefSourceValue, linkText } from "./RefSource";

const LINK: FieldType = { kind: "entity_ref", target_schema: "lamps" };
const LINKS: FieldType = {
  kind: "list",
  item_type: LINK,
  item_constraints: { min: null, max: null, readonly: false },
  min_len: 0,
  max_len: 4,
};
const to = (value: string): FieldValue => ({ kind: "entity_ref", value });
const list = (...ids: string[]): FieldValue => ({ kind: "list", value: ids.map(to) });
const KNOWN: RefSourceValue = {
  client: {
    mode: "preview",
    listCommands: async () => [],
    invokeCommand: async () => null,
    subscribeStudioEvents: () => () => {},
  },
  projectId: "p",
  rev: 1,
  nameOf: (_kind, id) => ({ "1": "Pier", "2": "Cellar" })[id],
  learn: () => {},
};
const words = (type: FieldType, value: FieldValue) => linkText(KNOWN, { field_type: type }, value);

describe("linkText", () => {
  it("names a list of links only once every name in it is known", () => {
    expect(words(LINKS, list("1", "2"))).toBe("Pier, Cellar");
    expect(words(LINKS, list("1", "9"))).toBeUndefined();
    expect(words(LINKS, list("9"))).toBeUndefined();
    expect(words(LINKS, list())).toBe("None");
  });

  it("names one link, or says that it isn't known", () => {
    expect(words(LINK, to("2"))).toBe("Cellar");
    expect(words(LINK, to("9"))).toBeUndefined();
    expect(words(LINK, to(" "))).toBe("nothing");
  });
});
