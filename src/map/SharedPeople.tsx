import { Button } from "@kb.ui/react";
import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { OutcomePlace, PreviewRecord, RecordRef, Shared } from "../outcome/model";
import { previewEdits } from "../outcome/usePreview";

export interface SharedPeopleProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly rev: number;
  readonly shared: Shared;
  /** Whoever is picked, who can be one of `shared`. */
  readonly person: PreviewRecord;
  readonly onPick: (mapId: string, person: RecordRef) => void;
}

const isSame = (a: RecordRef, b: RecordRef) => a.schema_id === b.schema_id && a.id === b.id;
const refOf = ({ schema_id, entity_id: id }: PreviewRecord): RecordRef => ({ schema_id, id });

/** Maps with one list of people name each of them once, so whoever is picked can have another id. */
function isPicked(other: PreviewRecord, person: PreviewRecord): boolean {
  if (isSame(refOf(other), refOf(person))) return true;
  const [a, b] = [other.before.outcome, person.before.outcome];
  const at = a?.place;
  const isSameList = at && person.before.shared?.records.some((map) => isSame(map, at.map));
  const isSameSquare = at?.x === b?.place?.x && at?.y === b?.place?.y;
  return Boolean(isSameList && isSameSquare && a?.main.title.text === b?.main.title.text);
}

/** Links to the others who change too. Without an answer there are none, and the count stays. */
export function SharedPeople(p: SharedPeopleProps) {
  const { client, projectId, rev, person } = p;
  // As text, because each preview brings the same people in a new list.
  const ids = JSON.stringify(
    p.shared.records.filter((r) => r.schema_id === person.schema_id).map(({ id }) => id),
  );
  const { schema_id: schemaId } = person;
  const [read, setRead] = useState<readonly PreviewRecord[]>([]);
  useEffect(() => {
    let active = true;
    const asked = (JSON.parse(ids) as string[]).map((entityId) => ({
      schemaId,
      entityId,
      fields: {},
    }));
    const reading = asked.length > 0 ? previewEdits(client, projectId, rev, asked) : null;
    reading?.then(
      (people) => active && setRead(people),
      () => active && setRead([]),
    );
    return () => {
      active = false;
    };
  }, [client, projectId, rev, schemaId, ids]);

  const here = person.before.outcome?.place?.map;
  /** With the square, as those who share a fight can share their name too. */
  const nameOf = (other: PreviewRecord, { map, map_name, x, y }: OutcomePlace) => {
    const name = other.before.outcome?.main.title.text ?? "";
    const where = here && isSame(map, here) ? "" : `, ${map_name}`;
    return `${name}${where}, ${x} across, ${y} down`;
  };
  const others = read.flatMap((other) => {
    const place = other.before.outcome?.place;
    return place && !isPicked(other, person) ? [{ other, place }] : [];
  });
  return others.map(({ other, place }) => (
    <Button
      key={other.entity_id}
      type="button"
      size="sm"
      variant="ghost"
      onClick={() => p.onPick(place.map.id, refOf(other))}
    >
      {nameOf(other, place)}
    </Button>
  ));
}
