import { type MadeUpRecord, type MadeUpRules, field, held, u8 } from "./madeUpPatrols";
import type { EntitySchema, FieldDescriptor, FieldType } from "./types";

/** Made-up records that aren't built like a patrol: each kind lacks something others have. */

const TIDES = ["Low tide", "High tide", "Slack water"];
const FIGUREHEADS = ["Gull", "Seal", "Heron", "Otter", "Crab", "Whale"];
const GOODS = ["Clam", "Kelp", "Leek", "Salt"];
export const HARBOUR_NAMES: Readonly<Record<string, readonly string[]>> = {
  tides: TIDES,
  figureheads: FIGUREHEADS,
  goods: GOODS,
};

const typed = (base: FieldDescriptor, field_type: FieldType): FieldDescriptor => ({
  ...base,
  field_type,
  constraints: { min: null, max: null, readonly: false },
});
const text = (name: string, label: string, max_len: number) =>
  typed(field(name, label, [0, 0], {}), { kind: "text", max_len });

/** Enough values in enough groups to fill several screens. */
const RIGGING: Readonly<Record<string, readonly string[]>> = {
  Sails: ["Jib", "Fore", "Main", "Mizzen", "Top", "Royal", "Stay", "Spare"],
  Hold: ["Rope", "Tar", "Nails", "Planks", "Canvas", "Oil", "Water", "Biscuit"],
  Deck: ["Lamps", "Buckets", "Hooks", "Nets", "Oars", "Barrels", "Bells", "Flags"],
  Crew: ["Cooks", "Riggers", "Rowers", "Lookouts", "Carpenters", "Pilots", "Fiddlers", "Cats"],
};
const riggingFields = Object.entries(RIGGING).flatMap(([group, labels]) =>
  labels.map((label) => field(`${group}_${label}`.toLowerCase(), label, [0, 99], { group })),
);

const schema = (id: string, label: string, fields: readonly FieldDescriptor[]): EntitySchema => ({
  id,
  label,
  fields,
});
export const HARBOUR_SCHEMAS: readonly EntitySchema[] = [
  schema("signs", "Signs", [text("words", "Words", 24)]),
  schema("doors", "Doors", [
    text("notice", "Notice", 16),
    typed(field("locked", "Locked", [0, 0], {}), { kind: "bool" }),
    field("steps", "Steps", [0, 40], {}),
    field("opens", "Opens at", [0, 2], { names: "tides" }),
    typed(field("made_of", "Made of", [0, 0], {}), { kind: "enum", variants: ["Oak", "Iron"] }),
  ]),
  schema("ships", "Ships", [
    field("figurehead", "Figurehead", [0, 5], { names: "figureheads", picture: "figureheads" }),
    field("speed", "Speed", [1, 30], {}),
    ...riggingFields,
  ]),
  schema("stews", "Stews", [
    text("name", "Name", 16),
    ...[0, 1].flatMap((member) => [
      field(`good_${member}`, `Ingredient ${member + 1} kind`, [0, 3], {
        short_label: "Kind",
        group: "Ingredients",
        member,
        names: "goods",
        picture: "goods",
      }),
      field(`cups_${member}`, `Ingredient ${member + 1} cups`, [1, 9], {
        short_label: "Cups",
        group: "Ingredients",
        member,
      }),
    ]),
  ]),
  schema("crews", "Crews", [
    ...["Bosun", "Cook", "Pilot"].map((job, member) =>
      field(`years_${member}`, `${job}'s years`, [0, 60], {
        short_label: "Years",
        group: "Crew",
        member,
      }),
    ),
  ]),
];

export const HARBOUR_ITEMS: Readonly<Record<string, readonly { id: string; label: string }[]>> = {
  signs: [{ id: "sign-0", label: "Pier sign" }],
  doors: [{ id: "door-0", label: "Cellar door" }],
  ships: [{ id: "ship-0", label: "The Grey Heron" }],
  stews: [{ id: "stew-0", label: "Dock stew" }],
  crews: [{ id: "crew-0", label: "Night crew" }],
};

const words = (value: string) => ({ kind: "text", value });
export const HARBOUR_RECORDS: Readonly<Record<string, MadeUpRecord["fields"]>> = {
  "sign-0": { words: words("No fishing") },
  "door-0": {
    notice: words("Mind the step"),
    locked: { kind: "bool", value: false },
    steps: u8(7),
    opens: u8(0),
    made_of: { kind: "enum", value: "Oak" },
  },
  "ship-0": {
    figurehead: u8(2),
    speed: u8(9),
    ...Object.fromEntries(riggingFields.map(({ name }, i) => [name, u8((i * 7) % 40)])),
  },
  "stew-0": {
    name: words("Dock stew"),
    good_0: u8(0),
    cups_0: u8(2),
    good_1: u8(2),
    cups_1: u8(1),
  },
  "crew-0": { years_0: u8(12), years_1: u8(3), years_2: u8(30) },
};

/** What the made-up agent suggests, one for each kind. */
export const HARBOUR_CHANGES: readonly (MadeUpRecord & { readonly suggestion: string })[] = [
  { schema_id: "signs", id: "sign-0", fields: { words: words("Fishing on Sundays") } },
  {
    schema_id: "doors",
    id: "door-0",
    fields: {
      notice: words("Keep out"),
      locked: { kind: "bool", value: true },
      steps: u8(9),
      opens: u8(2),
      made_of: { kind: "enum", value: "Iron" },
    },
  },
  { schema_id: "ships", id: "ship-0", fields: { figurehead: u8(4), speed: u8(14) } },
  { schema_id: "stews", id: "stew-0", fields: { good_1: u8(3), cups_1: u8(4) } },
  { schema_id: "crews", id: "crew-0", fields: { years_1: u8(4) } },
].map((change) => ({ ...change, suggestion: `preview-${change.schema_id}` }));

const part = (text: string, field: string | null = null) => ({ text, field });
const pictured = (set: string, names: readonly string[], value: unknown, field: string) => {
  const id = Number(held(value));
  return { set, id, label: names[id] ?? "", field };
};

/** Null for a door, which has nothing to show but its values. */
function outcomeOf({ schema_id, fields }: MadeUpRecord) {
  const count = (name: string, one: string) => {
    const n = Number(held(fields[name]));
    return part(`${n} ${one}${n === 1 ? "" : "s"}`, name);
  };
  switch (schema_id) {
    case "signs":
      return {
        main: { picture: null, title: part(String(held(fields.words)), "words"), details: [] },
        members: [],
      };
    case "ships":
      return {
        main: {
          picture: pictured("figureheads", FIGUREHEADS, fields.figurehead, "figurehead"),
          title: part("The Grey Heron"),
          details: [count("speed", "knot"), count("crew_rowers", "rower")],
        },
        members: [],
      };
    case "stews":
      return {
        main: { picture: null, title: part(String(held(fields.name)), "name"), details: [] },
        members: [0, 1].map((i) => ({
          picture: pictured("goods", GOODS, fields[`good_${i}`], `good_${i}`),
          title: part(GOODS[Number(held(fields[`good_${i}`]))] ?? "", `good_${i}`),
          details: [count(`cups_${i}`, "cup")],
        })),
      };
    case "crews":
      return {
        main: { picture: null, title: part("Night crew"), details: [] },
        members: ["Bosun", "Cook", "Pilot"].map((job, i) => ({
          picture: null,
          title: part(job),
          details: [count(`years_${i}`, "year")],
        })),
      };
    default:
      return null;
  }
}

export const harbourRules = (schemaId: string): MadeUpRules => ({
  schema: HARBOUR_SCHEMAS.find(({ id }) => id === schemaId),
  view: (record) => ({ record, names: {}, limits: {}, outcome: outcomeOf(record) }),
});
