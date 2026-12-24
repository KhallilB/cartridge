import type { EntitySchema, FieldConstraints, FieldDescriptor, FieldDisplay } from "./types";

/** Made-up records with a result to look at, for the browser preview. No game's names or art. */

type Fields = Readonly<Record<string, unknown>>;
export interface MadeUpRecord {
  readonly schema_id: string;
  readonly id: string;
  readonly fields: Fields;
}

const RANKS = ["Scout", "Guard", "Captain", "Warden"];
const BADGES = ["Feather", "Shield", "Crown", "Key"].concat(
  ["River", "Ember", "Frost", "Thorn"].flatMap((place) =>
    ["Watch", "Trail", "Bridge", "Lantern", "Storm", "Harvest Moon"].map((of) => `${place} ${of}`),
  ),
);
const BEASTS = [
  "Moss Hound",
  "Lantern Bat",
  "Clay Ox",
  "Ash Crow",
  "Tide Otter",
  "Bramble Boar",
  "Frost Hare",
  "Copper Newt",
  "Thorn Lynx",
  "Dusk Moth",
  "Pebble Toad",
  "River Stag",
  "Ember Fox",
  "Reed Heron",
  "Cave Ram",
  "Storm Finch",
  "Salt Crab",
  "Pine Marten",
];

export const PATROL_NAMES: Readonly<Record<string, readonly string[]>> = {
  ranks: RANKS,
  badges: BADGES,
  beasts: BEASTS,
};

export const field = (
  name: string,
  label: string,
  [min, max]: readonly [number, number],
  display: Partial<FieldDisplay>,
): FieldDescriptor => ({
  name,
  label,
  field_type: { kind: "u8" },
  constraints: { min, max, readonly: false },
  display: {
    short_label: null,
    group: null,
    member: null,
    names: null,
    picture: null,
    technical: false,
    ...display,
  },
});

const beast = (member: number) => [
  field(`beast_${member}`, `Beast ${member + 1} kind`, [0, 255], {
    short_label: "Kind",
    group: "Beasts",
    member,
    names: "beasts",
    picture: "beasts",
  }),
  field(`level_${member}`, `Beast ${member + 1} level`, [1, 100], {
    short_label: "Level",
    group: "Beasts",
    member,
  }),
];

const patrolSchema = (id: string, label: string, most: number): EntitySchema => ({
  id,
  label,
  fields: [
    {
      ...field("name", "Name", [0, 0], { group: "Who leads it" }),
      field_type: { kind: "text", max_len: 10 },
      constraints: { min: null, max: null, readonly: false },
    },
    field("rank", "Patrol rank", [0, 255], {
      short_label: "Rank",
      group: "Who leads it",
      names: "ranks",
    }),
    field("badge", "Badge", [0, 255], {
      group: "Who leads it",
      names: "badges",
      picture: "badges",
    }),
    field("carts", "Carts", [1, 4], { group: "Supplies" }),
    field("size", "Number of beasts", [1, most], { short_label: "How many", group: "Beasts" }),
    ...Array.from({ length: most }, (_, member) => beast(member)).flat(),
    field("mood", "Mood code", [0, 255], { technical: true }),
  ],
});

export const PATROL_SCHEMA = patrolSchema("patrols", "Patrols", 2);
/** The same with room for six beasts, to see a long result. */
export const CARAVAN_SCHEMA = patrolSchema("caravans", "Caravans", 6);

export const u8 = (value: number) => ({ kind: "u8", value });

export const PATROL: MadeUpRecord = {
  schema_id: PATROL_SCHEMA.id,
  id: "tollgate",
  fields: {
    name: { kind: "text", value: "MARA" },
    rank: u8(2),
    badge: u8(2),
    carts: u8(1),
    size: u8(2),
    beast_0: u8(0),
    level_0: u8(12),
    beast_1: u8(1),
    level_1: u8(14),
    mood: u8(3),
  },
};

export const CARAVAN: MadeUpRecord = {
  schema_id: CARAVAN_SCHEMA.id,
  id: "saltroad",
  fields: {
    ...PATROL.fields,
    name: { kind: "text", value: "ODA" },
    size: u8(6),
    ...Object.fromEntries(
      Array.from({ length: 6 }, (_, i) => [
        [`beast_${i}`, u8(5 + i * 2)],
        [`level_${i}`, u8(21 + i * 3)],
      ]).flat(),
    ),
  },
};

/** What the made-up agent suggests for it. */
export const PATROL_CHANGES: Fields = { rank: u8(3), beast_1: u8(15), level_1: u8(20) };

export const held = (value: unknown): unknown =>
  typeof value === "object" && value !== null && "value" in value ? value.value : undefined;
const pictureOf = (set: string, names: readonly string[], fields: Fields, field: string) => {
  const id = Number(held(fields[field]));
  return names[id] ? { set, id, label: names[id], field } : null;
};
const nameIn = (list: readonly string[], value: unknown) =>
  list[Number(held(value))] ?? `${held(value)}, Unknown`;

export function patrolView(record: MadeUpRecord) {
  const { fields } = record;
  const beasts = [0, 1, 2, 3, 4, 5].filter(
    (i) => i < Number(held(fields.size)) && `beast_${i}` in fields,
  );
  const gone = (name: string) => /_\d$/.test(name) && !beasts.includes(Number(name.slice(-1)));
  const original = record.schema_id === CARAVAN.schema_id ? CARAVAN : PATROL;
  const size = Number(held(original.fields.size));
  return {
    record: {
      ...record,
      fields: Object.fromEntries(Object.entries(fields).filter(([name]) => !gone(name))),
    },
    names: {},
    limits: {
      carts: { min: 1, max: 1, reason: "1 of 1, can't add more yet" },
      size: { min: 1, max: size, reason: "Patrols can't grow yet" },
    },
    outcome: {
      main: {
        picture: pictureOf("badges", BADGES, fields, "badge"),
        title: {
          text: `${nameIn(RANKS, fields.rank).toUpperCase()} ${held(fields.name)}`,
          field: "rank",
        },
        details: [],
      },
      members: beasts.map((i) => ({
        picture: pictureOf("beasts", BEASTS, fields, `beast_${i}`),
        title: { text: nameIn(BEASTS, fields[`beast_${i}`]), field: `beast_${i}` },
        details: [{ text: `Lv ${held(fields[`level_${i}`])}`, field: `level_${i}` }],
      })),
    },
  };
}

/** Refuses a number its field can't hold or its record doesn't allow. */
function limitError(
  schema: EntitySchema,
  limits: Readonly<Record<string, Limit>>,
  changes: Fields,
): string | null {
  for (const { name, label, constraints } of schema.fields) {
    const value = held(changes[name]);
    const { min, max } = limits[name] ?? constraints;
    if (typeof value !== "number") continue;
    if ((min !== null && value < min) || (max !== null && value > max))
      return `${label}: must be ${min ?? 0} to ${max}`;
  }
  return null;
}

/** Refuses what a real game would: a letter it can't store, and an edit to a beast that left. */
export function patrolError(after: MadeUpRecord, changes: Fields): string | null {
  const odd = /[^A-Za-z .-]/.exec(String(held(after.fields.name)));
  if (odd) return `Name: can't use the character '${odd[0]}'`;
  const left = Number(held(after.fields.size));
  const gone = Object.keys(changes)
    .map((name) => Number(/_(\d)$/.exec(name)?.[1] ?? 0) + 1)
    .find((member) => member > left);
  return gone ? `Beast ${gone}: the patrol has only ${left}` : null;
}

export function patrolNotes({ fields: before }: MadeUpRecord, { fields: after }: MadeUpRecord) {
  const same = (name: string) => held(before[name]) === held(after[name]);
  if (same("rank") || !same("badge")) return [];
  const usual = Number(held(after.rank));
  const text = `Still the ${nameIn(BADGES, after.badge)} badge.`;
  const offer = BADGES[usual] && { label: `Use ${BADGES[usual]}`, value: u8(usual) };
  return [{ field: "badge", text, offer: offer || null }];
}

type Limit = Pick<FieldConstraints, "min" | "max">;
export interface MadeUpRules {
  /** Its fields' limits are checked when it is given. */
  readonly schema?: EntitySchema;
  readonly view: (record: MadeUpRecord) => { readonly limits: Readonly<Record<string, Limit>> };
  readonly error?: (after: MadeUpRecord, changes: Fields) => string | null;
  readonly notes?: (before: MadeUpRecord, after: MadeUpRecord) => readonly unknown[];
}

/** The records of a `change_preview` reply. `find` throws for a record that doesn't exist. */
export function previewMadeUp(
  edits: unknown,
  find: (schemaId: string, entityId: string) => MadeUpRecord,
  rulesFor: (schemaId: string) => MadeUpRules,
  nameOf: (schemaId: string, entityId: string) => string | null = () => null,
) {
  const asked = edits as readonly { schema_id: string; entity_id: string; fields: Fields }[];
  return asked.map(({ schema_id, entity_id, fields }) => {
    const { schema, view, error: refuse, notes } = rulesFor(schema_id);
    const before = find(schema_id, entity_id);
    const after = { ...before, fields: { ...before.fields, ...fields } };
    const pastLimit = schema && limitError(schema, view(before).limits, fields);
    const names = Object.keys(fields);
    const isSame = (name: string) => held(before.fields[name]) === held(fields[name]);
    const nothing = names.length > 0 && names.every(isSame) ? "This changes nothing" : null;
    const error = pastLimit ?? refuse?.(after, fields) ?? nothing;
    return {
      schema_id,
      entity_id,
      label: nameOf(schema_id, entity_id),
      before: view(before),
      after: error === null ? view(after) : null,
      notes: error === null ? (notes?.(before, after) ?? []) : [],
      error,
    };
  });
}
