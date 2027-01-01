import {
  GUILD_CHANGES,
  GUILD_ITEMS,
  GUILD_NAMES,
  GUILD_RECORDS,
  GUILD_SCHEMAS,
  guildRules,
} from "./madeUpGuild";
import {
  HARBOUR_CHANGES,
  HARBOUR_ITEMS,
  HARBOUR_NAMES,
  HARBOUR_RECORDS,
  HARBOUR_SCHEMAS,
  harbourRules,
} from "./madeUpHarbour";
import {
  CARAVAN,
  CARAVAN_SCHEMA,
  type MadeUpRecord,
  type MadeUpRules,
  PATROL,
  PATROL_CHANGES,
  PATROL_NAMES,
  PATROL_SCHEMA,
  patrolError,
  patrolNotes,
  patrolView,
} from "./madeUpPatrols";
import { VILLAGE_RECORDS, VILLAGE_SCHEMAS, villageRules } from "./madeUpVillage";
import type { EntitySchema, FieldDisplay } from "./types";

/** A made-up game for the browser preview. */
export interface MadeUpGame {
  /** False for a game Cartridge doesn't know, which has only bytes. */
  readonly known: boolean;
  /** True when its records can be made, linked and deleted. Their ids then name their kind. */
  readonly isAuthored?: boolean;
  readonly schemas: readonly EntitySchema[];
  /** What the record list calls each record, by kind. */
  readonly items: Readonly<Record<string, readonly { id: string; label: string }[]>>;
  readonly names: Readonly<Record<string, readonly string[]>>;
  readonly records: Readonly<Record<string, MadeUpRecord["fields"]>>;
  readonly rulesFor: (schemaId: string) => MadeUpRules;
  /** What the made-up agent suggests, by suggestion id. */
  readonly suggestions: Readonly<Record<string, Readonly<Record<string, unknown>>>>;
}

/** The parts of a suggestion that the runtime stores for one record. */
export const recordChange = ({ schema_id, id, fields }: MadeUpRecord) => ({
  schema_id,
  entity_id: id,
  fields,
  patches: [],
});

/** Two numbers, one of them below zero, and a part that isn't one. */
const PARTS_CHANGE = {
  what_changes: "You start with more lives and run faster, and the first door leads to the attic.",
  patches: [
    { offset: 157, bytes: [5] },
    { offset: 66, bytes: [1] },
    { offset: 64, bytes: [12, 223] },
  ],
  parts: [
    { name: "Lives at the start", number: true, can_be_negative: false },
    { name: "Speed", number: true, can_be_negative: true },
    { name: "Where the first door leads", number: false, can_be_negative: false },
  ],
};

const shownAs = (display: Partial<FieldDisplay>): FieldDisplay => ({
  short_label: null,
  group: null,
  member: null,
  names: null,
  picture: null,
  technical: false,
  ...display,
});

const previewSection = (kind: number, offset: number): Record<string, unknown> => ({
  kind: { kind: "u8", value: kind },
  bank: { kind: "u8", value: 1 },
  offset: { kind: "u32", value: offset },
  copies: { kind: "u8", value: 1 },
  address: { kind: "pointer", value: 0x08000000 + offset },
});

const SECTION_SCHEMA: EntitySchema = {
  id: "rom_sections",
  label: "Game sections",
  fields: [
    {
      name: "kind",
      label: "Section kind",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 255, readonly: false },
      display: shownAs({ short_label: "Kind", group: "What it holds", names: "kinds" }),
    },
    {
      name: "bank",
      label: "Memory bank",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 23, readonly: false },
      display: shownAs({ short_label: "Bank", group: "Where it is", names: "banks" }),
    },
    {
      name: "offset",
      label: "Offset",
      field_type: { kind: "u32" },
      constraints: { min: 0, max: 255, readonly: false },
      display: shownAs({ group: "Where it is" }),
    },
    {
      name: "copies",
      label: "Copies",
      field_type: { kind: "u8" },
      constraints: { min: 1, max: 4, readonly: false },
      display: shownAs({ group: "Copies" }),
    },
    {
      name: "address",
      label: "Stored address",
      field_type: { kind: "pointer" },
      constraints: { min: null, max: null, readonly: true },
      display: shownAs({ technical: true }),
    },
  ],
};

const isPatrol = (schemaId: unknown) =>
  schemaId === PATROL.schema_id || schemaId === CARAVAN.schema_id;

const sectionView = (record: MadeUpRecord) => ({
  record,
  names: {},
  limits: { copies: { min: 1, max: 1, reason: "1 of 1, can't add more yet" } },
  outcome: null,
});

/** Records built alike: someone in charge, and the beasts with them. */
const PATROLS: MadeUpGame = {
  known: true,
  schemas: [SECTION_SCHEMA, PATROL_SCHEMA, CARAVAN_SCHEMA],
  items: {
    patrols: [{ id: PATROL.id, label: "Tollgate Patrol" }],
    caravans: [{ id: CARAVAN.id, label: "Salt Road Caravan" }],
    rom_sections: [
      { id: "hdr-entry", label: "Header Entry Point" },
      { id: "hdr-title", label: "Game title" },
      { id: "hdr-checksum", label: "Header Complement Check" },
    ],
  },
  /** One short list, with a repeated name, and one long enough to search. */
  names: {
    ...PATROL_NAMES,
    kinds: ["Code (0)", "Text", "Code (2)"],
    banks: Array.from({ length: 24 }, (_, i) => `Bank ${String.fromCharCode(65 + i)}`),
  },
  records: {
    "hdr-entry": previewSection(0, 0),
    "hdr-title": previewSection(1, 160),
    "hdr-checksum": previewSection(9, 189),
    [PATROL.id]: PATROL.fields,
    [CARAVAN.id]: CARAVAN.fields,
  },
  rulesFor: (schemaId) =>
    isPatrol(schemaId)
      ? {
          schema: schemaId === CARAVAN.schema_id ? CARAVAN_SCHEMA : PATROL_SCHEMA,
          view: patrolView,
          error: patrolError,
          notes: patrolNotes,
        }
      : { schema: SECTION_SCHEMA, view: sectionView },
  suggestions: {
    "preview-suggestion": recordChange({ ...PATROL, fields: PATROL_CHANGES }),
    "preview-bytes": PARTS_CHANGE,
  },
};

/** Records that each lack something: a picture, members, a name of their own, or anything to show. */
const HARBOUR: MadeUpGame = {
  known: true,
  schemas: HARBOUR_SCHEMAS,
  items: HARBOUR_ITEMS,
  names: HARBOUR_NAMES,
  records: HARBOUR_RECORDS,
  rulesFor: harbourRules,
  suggestions: Object.fromEntries(
    HARBOUR_CHANGES.map((change) => [change.suggestion, recordChange(change)]),
  ),
};

/** Records with stats instead of a team, some of them below zero. */
const GUILD: MadeUpGame = {
  known: true,
  schemas: GUILD_SCHEMAS,
  items: GUILD_ITEMS,
  names: GUILD_NAMES,
  records: GUILD_RECORDS,
  rulesFor: guildRules,
  suggestions: Object.fromEntries(
    GUILD_CHANGES.map((change) => [change.suggestion, recordChange(change)]),
  ),
};

const UNKNOWN: MadeUpGame = {
  known: false,
  schemas: [],
  items: {},
  names: {},
  records: {},
  rulesFor: () => ({ view: () => ({ limits: {} }) }),
  suggestions: { "preview-bytes": PARTS_CHANGE },
};

const VILLAGE: MadeUpGame = {
  known: true,
  isAuthored: true,
  schemas: VILLAGE_SCHEMAS,
  items: {},
  names: {},
  records: VILLAGE_RECORDS,
  rulesFor: villageRules,
  suggestions: {},
};

const GAMES = {
  village: VILLAGE,
  patrols: PATROLS,
  harbour: HARBOUR,
  guild: GUILD,
  unknown: UNKNOWN,
};
export type MadeUpGameName = keyof typeof GAMES;

/** The patrols unless another is named, as in `?game=harbour`. */
export const madeUpGame = (name: string | null): MadeUpGame =>
  name !== null && Object.hasOwn(GAMES, name) ? GAMES[name as MadeUpGameName] : PATROLS;
