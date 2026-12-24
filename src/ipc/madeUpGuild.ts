import { type MadeUpRecord, type MadeUpRules, field, held, u8 } from "./madeUpPatrols";
import type { EntitySchema, FieldDescriptor } from "./types";

/** Made-up records with many facts and no pictures: a person's stats, and what a tool can do. */

const STATS = ["Vigour", "Grip", "Wit", "Pace", "Nerve", "Shell", "Calm", "Heft"];
/** Only one trade has this. */
const BREATH = "Breath";
/** Two share a name, so they carry their numbers, as Cartridge sends them. */
const TRADES = ["Courier (0)", "Mason", "Courier (2)", "Diver"];
const GIVEN = [
  [31, 14, 22, 40, 17, 11, 26, 8],
  [44, 37, 13, -6, 28, 35, 19, 48],
  [33, 12, 25, 43, 15, 10, 29, 7],
  [38, 24, 18, 27, 41, 16, 34, 21],
];
const SORTS = ["Hook", "Charm"];
export const GUILD_NAMES: Readonly<Record<string, readonly string[]>> = {
  trades: TRADES,
  sorts: SORTS,
};

const signed = (kind: "i8" | "i16", base: FieldDescriptor): FieldDescriptor => ({
  ...base,
  field_type: { kind },
});
const statFields = STATS.flatMap((stat, member) => {
  const shown = { group: "Stats", member };
  const name = stat.toLowerCase();
  const bonus = field(name, `${stat} bonus`, [-20, 20], { ...shown, short_label: "Bonus" });
  return [
    signed("i8", bonus),
    field(`${name}_gain`, `${stat} gain`, [0, 100], { ...shown, short_label: "Gain" }),
  ];
});
export const GUILD_SCHEMAS: readonly EntitySchema[] = [
  {
    id: "people",
    label: "People",
    fields: [
      field("trade", "Trade", [0, 3], { names: "trades" }),
      signed("i16", field("coins", "Coins", [-500, 500], {})),
      ...statFields,
    ],
  },
  {
    id: "tools",
    label: "Tools",
    fields: [
      field("sort", "Sort", [0, 1], { names: "sorts" }),
      field("force", "Force", [0, 40], {}),
      field("aim", "Aim", [0, 100], {}),
      field("weight", "Weight", [0, 30], {}),
      field("luck", "Luck", [0, 50], {}),
      field("reach", "Reach", [1, 9], {}),
      field("price", "Price", [0, 250], {}),
      field("days", "Days", [1, 99], {}),
    ],
  },
];

export const GUILD_ITEMS: Readonly<Record<string, readonly { id: string; label: string }[]>> = {
  people: [{ id: "person-0", label: "Tamsin Vole" }],
  tools: [{ id: "tool-0", label: "Copper Hook" }],
};

const i8 = (value: number) => ({ kind: "i8", value });
const i16 = (value: number) => ({ kind: "i16", value });
export const GUILD_RECORDS: Readonly<Record<string, MadeUpRecord["fields"]>> = {
  "person-0": {
    trade: u8(0),
    coins: i16(-85),
    ...Object.fromEntries(
      STATS.flatMap((stat, i) => [
        [stat.toLowerCase(), i8([4, 0, -2, -5, 0, 0, 3, 0][i] ?? 0)],
        [`${stat.toLowerCase()}_gain`, u8(12 + ((i * 17) % 60))],
      ]),
    ),
  },
  "tool-0": {
    sort: u8(0),
    force: u8(17),
    aim: u8(64),
    weight: u8(22),
    luck: u8(8),
    reach: u8(3),
    price: u8(145),
    days: u8(28),
  },
};

/** What the made-up agent suggests, one for each kind. */
export const GUILD_CHANGES: readonly (MadeUpRecord & { readonly suggestion: string })[] = [
  { schema_id: "people", id: "person-0", fields: { trade: u8(1), pace: i8(-7), wit_gain: u8(80) } },
  { schema_id: "tools", id: "tool-0", fields: { force: u8(21), days: u8(19) } },
].map((change) => ({ ...change, suggestion: `preview-${change.schema_id}` }));

const part = (text: string | number, field: string | null, label: string | null = null) => ({
  text: String(text),
  field,
  label,
});

function outcomeOf({ schema_id, fields }: MadeUpRecord) {
  const number = (name: string) => Number(held(fields[name]));
  if (schema_id === "people") {
    const trade = number("trade");
    const stats = STATS.map((stat, i) => {
      const name = stat.toLowerCase();
      const total = (GIVEN[trade]?.[i] ?? 0) + number(name);
      const gain = part(`${number(`${name}_gain`)}%`, `${name}_gain`, "Gain");
      return { picture: null, title: part(stat, null), details: [part(total, name), gain] };
    });
    const breath = { picture: null, title: part(BREATH, null), details: [part(26, "trade")] };
    return {
      main: {
        picture: null,
        title: part("Tamsin Vole", null),
        details: [
          part(TRADES[trade] ?? "", "trade", "Trade"),
          part(number("coins"), "coins", "Coins"),
        ],
      },
      members: TRADES[trade] === "Diver" ? [...stats, breath] : stats,
    };
  }
  const shared = [
    part(`${number("price")} coins`, "price", "Price"),
    part(`Lasts ${number("days")} days`, "days"),
  ];
  const hook = [
    part(number("force"), "force", "Force"),
    part(`${number("aim")}%`, "aim", "Aim"),
    part(number("weight"), "weight", "Weight"),
    part(`${number("luck")}%`, "luck", "Luck"),
    part(number("reach"), "reach", "Reach"),
    part("Catches ropes", null),
  ];
  return {
    main: {
      picture: null,
      title: part(`Copper ${SORTS[number("sort")]}`, "sort"),
      details: number("sort") === 0 ? [...hook, ...shared] : [part("Warms hands", null), ...shared],
    },
    members: [],
  };
}

/** What the record calls its own choice, as every list does. */
const namesOf = ({ fields }: MadeUpRecord) =>
  Object.fromEntries(
    [["trade", TRADES] as const, ["sort", SORTS] as const].flatMap(([field, names]) => {
      const name = names[Number(held(fields[field]))];
      return fields[field] && name ? [[field, name]] : [];
    }),
  );

export const guildRules = (schemaId: string): MadeUpRules => ({
  schema: GUILD_SCHEMAS.find(({ id }) => id === schemaId),
  view: (record) => ({ record, names: namesOf(record), limits: {}, outcome: outcomeOf(record) }),
});
