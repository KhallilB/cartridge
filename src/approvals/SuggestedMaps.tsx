import type { StudioClient } from "../ipc/client";
import { MapStill } from "../map/MapStill";
import { inWords, sameSquare } from "../map/place";
import { type SuggestedPerson, mapsIn } from "./people";
import type { SuggestedRecords } from "./useSuggestedRecords";

export interface SuggestedMapsProps {
  readonly suggestion: SuggestedRecords;
  readonly client: StudioClient;
  /** Everyone, and those that aren't folded away. */
  readonly people: readonly SuggestedPerson[];
  readonly shown: readonly SuggestedPerson[];
  /** Reviews it there. Missing once that is over. */
  readonly onShow: ((mapId: string) => void) | undefined;
}

/** A picture says who it is about by name, as far as that can be listened to. */
const NAMED = 3;

/** "MOSS WARDEN goes to 4 across, 6 down". */
function whatHappens({ label, before, after }: SuggestedPerson, mapId: string): string {
  const to = after?.map.id === mapId ? after : null;
  if (!to) return after ? `${label} leaves` : `${label} changes`;
  const isThere = before?.map.id === mapId && sameSquare(before, to);
  return isThere ? `${label} changes` : `${label} goes to ${inWords(to)}`;
}

/** One picture for each map with someone who is shown. */
export function SuggestedMaps({ suggestion, client, people, shown, onShow }: SuggestedMapsProps) {
  const maps = mapsIn(shown);
  if (maps.length === 0) return null;
  const records = suggestion.records.map(({ preview }) => preview);
  const { projectId, rev } = suggestion.pictures;
  return (
    <div className="crt-suggested-maps">
      {maps.map(({ map, map_name }) => {
        const words = people
          .filter((each) => each.isChanged)
          .filter(({ before, after }) => [before, after].some((at) => at?.map.id === map.id))
          .map((person) => whatHappens(person, map.id));
        const others = words.length - NAMED;
        const said = [...words.slice(0, NAMED), ...(others > 0 ? [`And ${others} more`] : [])];
        return (
          <MapStill
            key={map.id}
            source={{ client, projectId, rev }}
            map={{ ...map, name: map_name }}
            records={records}
            label={said.map((words) => `${words}.`).join(" ")}
            onOpen={onShow && (() => onShow(map.id))}
          />
        );
      })}
    </div>
  );
}
