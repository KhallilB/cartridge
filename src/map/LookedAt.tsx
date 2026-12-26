import { Button } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { ToolItem } from "../chat/toolSummary";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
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

type Answers = Map<string, Promise<Seen | null>>;
/** What was found in the latest version, for every group that names the same records. */
const kept = new WeakMap<StudioClient, { readonly of: string; readonly answers: Answers }>();

/** Asks for all at once. One bad record or a long answer fails that, so then each half is asked for
 * alone. */
async function ask(
  client: StudioClient,
  projectId: string,
  rev: number,
  keys: readonly string[],
): Promise<ReadonlyMap<string, Seen | null>> {
  const edits = keys.map((key) => {
    const at = key.indexOf("#");
    return { schemaId: key.slice(0, at), entityId: key.slice(at + 1), fields: {} };
  });
  try {
    const views = await previewEdits(client, projectId, rev, edits);
    return new Map(
      views.map(({ schema_id, entity_id: id, before: { outcome } }) => {
        const ref = { schema_id, id };
        const map = outcome?.place?.map.id;
        return [refKey(ref), map ? { ref, name: outcome.main.title.text, mapId: map } : null];
      }),
    );
  } catch (err) {
    if (keys.length === 1 || parseErrorPayload(err).code !== "INVALID_PARAMS") return new Map();
    const middle = Math.ceil(keys.length / 2);
    const halves = [keys.slice(0, middle), keys.slice(middle)];
    const found = await Promise.all(halves.map((half) => ask(client, projectId, rev, half)));
    return new Map(found.flatMap((each) => [...each]));
  }
}

/** Those of these records that are on a map, with the name they have there. */
async function findSeen(client: StudioClient, projectId: string, rev: number, keys: string[]) {
  const of = `${projectId} ${rev}`;
  let version = kept.get(client);
  if (version?.of !== of) {
    version = { of, answers: new Map() };
    kept.set(client, version);
  }
  const { answers } = version;
  const missing = keys.filter((key) => !answers.has(key));
  const asked = missing.length > 0 ? ask(client, projectId, rev, missing) : null;
  for (const key of missing) {
    const answer = asked?.then((found) => {
      // It may work another time.
      if (!found.has(key)) answers.delete(key);
      return found.get(key) ?? null;
    });
    if (answer) answers.set(key, answer);
  }
  const found = await Promise.all(keys.map((key) => answers.get(key)));
  return found.filter((seen) => seen != null);
}

export interface LookedAtProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly tools: readonly ToolItem[];
  /** Whether more can still be read. The chat is read out as it grows, so links come together. */
  readonly isGrowing: boolean;
  readonly onOpen: (mapId: string, record: RecordRef) => void;
}

/** Who on a map a run of tool calls read or pointed to, each as a link to them there. */
export function LookedAt(props: LookedAtProps) {
  const { client, projectId, headRev, tools, isGrowing, onOpen } = props;
  const [seen, setSeen] = useState<readonly Seen[]>([]);
  // The last read of someone counts. A map is no one, and would send all its squares.
  const reads = isGrowing ? [] : tools.flatMap(readsIn).map(({ key }) => key);
  const keys = [...new Set(reads.filter((key) => !key.startsWith("maps#")).reverse())];
  const asked = JSON.stringify(keys.slice(0, ASKED).reverse());
  // A line in the chat isn't read again for each version.
  const rev = useRef(headRev);
  rev.current = headRev;
  useEffect(() => {
    const wanted: string[] = JSON.parse(asked);
    let isLatest = true;
    const show = (found: readonly Seen[]) => isLatest && setSeen(found);
    if (wanted.length > 0) void findSeen(client, projectId, rev.current, wanted).then(show);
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
