import { Button } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { ToolItem } from "../chat/toolSummary";
import type { StudioClient } from "../ipc/client";
import type { RecordRef } from "../outcome/model";
import { previewEdits } from "../outcome/usePreview";
import { readsIn } from "./agentReads";
import { refKey } from "./look";

/** How many are listed, and among how many of the last reads they are looked for. */
const [SHOWN, ASKED] = [3, 50];

interface Seen {
  readonly ref: RecordRef;
  readonly name: string;
  readonly mapId: string;
}

/** Those of these records that are on a map, with the name they have there. */
async function findSeen(client: StudioClient, projectId: string, rev: number, keys: string[]) {
  const edits = keys.map((key) => {
    const at = key.indexOf("#");
    return { schemaId: key.slice(0, at), entityId: key.slice(at + 1), fields: {} };
  });
  const views = await previewEdits(client, projectId, rev, edits);
  return views.flatMap(({ schema_id, entity_id: id, before: { outcome } }): Seen[] => {
    if (!outcome?.place) return [];
    return [{ ref: { schema_id, id }, name: outcome.main.title.text, mapId: outcome.place.map.id }];
  });
}

export interface LookedAtProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly tools: readonly ToolItem[];
  readonly onOpen: (mapId: string, record: RecordRef) => void;
}

/** Who on a map a run of tool calls read or pointed to, each as a link to them there. */
export function LookedAt({ client, projectId, headRev, tools, onOpen }: LookedAtProps) {
  const [seen, setSeen] = useState<readonly Seen[]>([]);
  // The last read of someone counts, and a line in the chat isn't read again for each version.
  const keys = [
    ...new Set(
      tools
        .flatMap(readsIn)
        .reverse()
        .map(({ key }) => key),
    ),
  ];
  const asked = JSON.stringify(keys.slice(0, ASKED).reverse());
  const rev = useRef(headRev);
  rev.current = headRev;
  useEffect(() => {
    let isLatest = true;
    const wanted: string[] = JSON.parse(asked);
    if (wanted.length === 0) return;
    // Without an answer there is no link, and the line above still says what was read.
    findSeen(client, projectId, rev.current, wanted).then(
      (found) => isLatest && setSeen(found),
      () => {},
    );
    return () => {
      isLatest = false;
    };
  }, [client, projectId, asked]);
  if (seen.length === 0) return null;
  const more = seen.length - SHOWN;
  return (
    <div className="crt-looked-at">
      {seen.slice(-SHOWN).map(({ ref, name, mapId }) => (
        <Button key={refKey(ref)} size="sm" variant="ghost" onClick={() => onOpen(mapId, ref)}>
          Looked at {name}
        </Button>
      ))}
      {more > 0 && <span className="wb-palette-meta">and {more} more</span>}
    </div>
  );
}
