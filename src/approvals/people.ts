import type { OutcomePlace } from "../outcome/model";
import { count } from "./model";
import type { SuggestedRecord } from "./useSuggestedRecords";

/** Someone on a map with the record behind them, or one record that belongs to nobody. */
export interface SuggestedPerson {
  readonly key: string;
  readonly label: string;
  /** Where the suggestion has them. Missing for a record that isn't someone on a map. */
  readonly place: OutcomePlace | undefined;
  /** Where they are now, and where they would be as far as that is known. */
  readonly before: OutcomePlace | undefined;
  readonly after: OutcomePlace | undefined;
  /** Every map that shows them there. */
  readonly mapIds: readonly string[];
  /** What is listed with them. A record that two people share is only with the first. */
  readonly records: readonly SuggestedRecord[];
  /** Whether anything about them changes, also in what they share. */
  readonly isChanged: boolean;
}

const placeOf = ({ preview: { before, after } }: SuggestedRecord) =>
  after?.outcome?.place ?? before.outcome?.place;

/** What is behind someone on a map, by the key of its record. */
function behind(record: SuggestedRecord): string | undefined {
  const { before, after } = record.preview;
  const linked = before.outcome?.linked ?? after?.outcome?.linked;
  return placeOf(record) && linked && `${linked.schema_id}:${linked.id}`;
}

function mapsOf({ preview: { before, after } }: SuggestedRecord): readonly string[] {
  const view = after?.outcome?.place ? after : before;
  const map = view.outcome?.place?.map;
  if (!map) return [];
  const others = view.shared?.records.filter(({ schema_id }) => schema_id === map.schema_id) ?? [];
  return [map.id, ...others.map(({ id }) => id)];
}

/** Joins each person with what is behind them, in the order the people themselves come in. */
export function peopleIn(records: readonly SuggestedRecord[]): readonly SuggestedPerson[] {
  const owners = new Map<string, SuggestedRecord>();
  for (const record of records) {
    const key = behind(record);
    if (key !== undefined && !owners.has(key)) owners.set(key, record);
  }
  const byKey = new Map(records.map((record) => [record.key, record]));
  const ownerOf = (record: SuggestedRecord) =>
    (placeOf(record) ? undefined : owners.get(record.key)) ?? record;
  const groups = new Map<SuggestedRecord, SuggestedRecord[]>();
  for (const record of records) if (ownerOf(record) === record) groups.set(record, []);
  for (const record of records) groups.get(ownerOf(record))?.push(record);
  return [...groups].map(([owner, own]) => {
    const shared = byKey.get(behind(owner) ?? "");
    return {
      key: owner.key,
      label: owner.label,
      place: placeOf(owner),
      before: owner.preview.before.outcome?.place,
      after: owner.preview.after?.outcome?.place,
      mapIds: mapsOf(owner),
      records: own,
      isChanged: [...own, ...(shared ? [shared] : [])].some(({ changeCount }) => changeCount > 0),
    };
  });
}

/** Every map that someone stands on or goes to, each once. */
export function mapsIn(all: readonly SuggestedPerson[]): readonly OutcomePlace[] {
  const places = all.flatMap(({ before, after }) => [after, before].flatMap((at) => at ?? []));
  return places.filter(({ map }, i) => places.findIndex((at) => at.map.id === map.id) === i);
}

/** "2 people and 1 record". */
export function inWords(all: readonly SuggestedPerson[]): string {
  const people = all.filter(({ place }) => place).length;
  const others = all.length - people;
  return [
    ...(people > 0 ? [people === 1 ? "1 person" : `${people} people`] : []),
    ...(others > 0 ? [count(others, "record")] : []),
  ].join(" and ");
}

/** What a suggestion is about: how many, or the name of the only one. */
export const nameOf = (all: readonly SuggestedPerson[]): string | undefined =>
  all.length > 1 ? inWords(all) : all[0]?.label;

/** Says how many it covers once that is more than one person. */
export function approveWords(all: readonly SuggestedPerson[], edited: boolean): string {
  const changed = all.filter(({ isChanged }) => isChanged);
  const isMany = changed.filter(({ place }) => place).length > 1;
  return ["Approve", isMany && inWords(changed), edited && "with edits"].filter(Boolean).join(" ");
}

interface OnMap {
  /** Empty for those that aren't on one. */
  readonly id: string;
  readonly name: string;
  readonly people: readonly SuggestedPerson[];
}
/** Map by map, and last what isn't on any. */
export function byMap(all: readonly SuggestedPerson[]): readonly OnMap[] {
  const maps = new Map<string, SuggestedPerson[]>();
  for (const each of all) {
    const id = each.place?.map.id ?? "";
    maps.set(id, [...(maps.get(id) ?? []), each]);
  }
  const groups = [...maps].map(([id, people]) => {
    const name = people[0]?.place?.map_name ?? "Not on a map";
    return { id, name, people };
  });
  return groups.sort((a, b) => Number(a.id === "") - Number(b.id === ""));
}

/** Whose values a review shows: whoever was chosen, or else the first on the open map. */
export const personAt = (
  all: readonly SuggestedPerson[],
  { person, mapId }: { readonly person?: string | undefined; readonly mapId: string },
): SuggestedPerson | undefined =>
  all.find(({ key }) => key === person) ??
  all.find(({ mapIds }) => mapIds.includes(mapId)) ??
  byMap(all)[0]?.people[0];
