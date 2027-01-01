import type { MadeUpRecord, MadeUpRules } from "./madeUpPatrols";
import type { EntitySchema, FieldDescriptor, FieldType, FieldValue } from "./types";

type Fields = MadeUpRecord["fields"];

const field = (
  name: string,
  label: string,
  field_type: FieldType,
  [min, max]: readonly [number | null, number | null] = [null, null],
): FieldDescriptor => ({ name, label, field_type, constraints: { min, max, readonly: false } });

const link = (target_schema: string): FieldType => ({ kind: "entity_ref", target_schema });
const EVERYTHING: EntitySchema["operations"] = ["read", "update", "create", "delete"];

/** Records that link to each other, and can be made and deleted. */
export const VILLAGE_SCHEMAS: readonly EntitySchema[] = [
  {
    id: "villagers",
    label: "Villagers",
    fields: [
      field("name", "Name", { kind: "text", max_len: 12 }),
      field("age", "Age", { kind: "u8" }, [1, 99]),
      field("mood", "Mood", { kind: "enum", variants: ["Calm", "Merry", "Grumpy"] }),
      field("home", "Home", link("places")),
      field("friends", "Friends", {
        kind: "list",
        item_type: link("villagers"),
        item_constraints: { min: null, max: null, readonly: false },
        min_len: 0,
        max_len: 3,
        unique: true,
      }),
    ],
    operations: EVERYTHING,
    creation_template: {
      name: { kind: "text", value: "" },
      age: { kind: "u8", value: 20 },
      mood: { kind: "enum", value: "Calm" },
    },
  },
  {
    id: "places",
    label: "Places",
    fields: [
      field("name", "Name", { kind: "text", max_len: 16 }),
      field("beds", "Beds", { kind: "u8" }, [0, 9]),
    ],
    operations: EVERYTHING,
    creation_template: {
      name: { kind: "text", value: "" },
      beds: { kind: "u8", value: 1 },
    },
  },
];

const LOOKS = ["Old", "Red", "Round", "Tall", "Mossy", "Sunny", "Quiet", "Crooked", "Low", "Blue"];
const KINDS = ["Mill", "Barn", "Bakery", "Cottage", "Forge", "Orchard", "Well"];
const PLACES = KINDS.flatMap((kind) => LOOKS.map((look) => `${look} ${kind}`));

const text = (value: string): FieldValue => ({ kind: "text", value });
const ref = (value: string): FieldValue => ({ kind: "entity_ref", value });
const villager = (name: string, age: number, mood: string, home: number, friends: string[]) => ({
  name: text(name),
  age: { kind: "u8", value: age } as const,
  mood: { kind: "enum", value: mood } as const,
  home: ref(`places:${home}`),
  friends: { kind: "list", value: friends.map(ref) } as const,
});

/** By kind, so that each version holds what there is as well as what it says. */
export const VILLAGE_RECORDS: Readonly<Record<string, Fields>> = {
  "villagers:1": villager("Odda", 41, "Merry", 0, ["villagers:2"]),
  "villagers:2": villager("Wenna", 19, "Calm", 12, []),
  "villagers:3": villager("Pell", 63, "Grumpy", 33, []),
  ...Object.fromEntries(
    PLACES.map((name, i) => [
      `places:${i}`,
      { name: text(name), beds: { kind: "u8", value: i % 5 } },
    ]),
  ),
};

export const villageRules = (schemaId: string): MadeUpRules => {
  const schema = VILLAGE_SCHEMAS.find(({ id }) => id === schemaId);
  return {
    ...(schema ? { schema } : {}),
    view: (record) => ({ record, names: {}, limits: {}, outcome: null }),
  };
};
