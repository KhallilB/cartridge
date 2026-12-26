import { Button } from "@kb.ui/react";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema } from "../ipc/types";
import { type MapLook, markKey, parseMapLook } from "../map/look";
import type { MapState, MapStore } from "../map/mapStore";
import { inWords } from "../map/place";
import { readLook } from "../map/useMapLook";
import { Icon } from "../shell/icons";
import { type Attachment, plainName } from "./context";

/** What a map had in one version. `look` is null if that couldn't be read. */
interface Read {
  readonly mapId: string;
  readonly rev: number;
  readonly look: MapLook | null;
}

export interface MapPick {
  /** Tells one pick from another. Null once it is left out. */
  readonly subject: string | null;
  /** What goes with a message sent now. Null while there is nothing to send. */
  readonly attachment: Attachment | null;
  /** Why the pick isn't sent. */
  readonly problem: string | null;
  /** Leaves it out until someone else is picked. Any map stays out until then. */
  readonly leaveOut: () => void;
  /** Reads the attachment again from the latest version. Fails if it isn't the same any more. */
  readonly check: () => Promise<Attachment>;
}

interface Source {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly schemas: readonly EntitySchema[];
}

/** Whoever has this key, a square for what has no record, or the map itself without a key. */
function find(
  { map, name: mapName, marks }: MapLook,
  key: string | null,
  schemas: readonly EntitySchema[],
): Attachment | null {
  if (key === null) return { kind: "map", mapId: map.id, mapName };
  const mark = marks.find((mark) => markKey(mark) === key);
  if (!mark) return null;
  const { record, name: label, x, y } = mark;
  if (!record) return { kind: "place", mapId: map.id, mapName, x, y };
  const { schema_id: schemaId, id: entityId } = record;
  const schemaLabel = schemas.find(({ id }) => id === schemaId)?.label ?? schemaId;
  return { kind: "entity", schemaId, schemaLabel, entityId, label, at: { x, y, mapName } };
}

/** The words on the chip: who or where, and on which map. */
function wordsOf(attachment: Attachment): readonly string[] {
  if (attachment.kind === "map") return [plainName(attachment.mapName)];
  if (attachment.kind === "place") return [inWords(attachment), plainName(attachment.mapName)];
  if (attachment.kind === "bytes" || !attachment.at) return [];
  return [plainName(attachment.label), plainName(attachment.at.mapName)];
}

async function readLatest({ client, projectId }: Source, mapId: string): Promise<MapLook> {
  const params = { project_id: projectId, map_id: mapId };
  const parsed = parseMapLook(await client.invokeCommand("map_look", params));
  if (!parsed.ok) throw new Error(parsed.error);
  const { project_id, look } = parsed.value;
  if (project_id !== projectId || look.map.id !== mapId)
    throw new Error("The answer was for a different map");
  return look;
}

/** Longer than a slow disk takes. Until then the message is nowhere to be seen. */
const CHECK_MS = 10_000;

/** Fails when it takes too long, as a check that never ends would keep the message. */
function inTime<T>(read: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout>;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error("it took too long")), CHECK_MS);
  });
  return Promise.race([read, late]).finally(() => clearTimeout(timer));
}

const notSent = (why: string, then: string) =>
  new Error(`${why} Your message wasn't sent. ${then}`);

const never = () => () => {};
/** A part of the open map's state, or null without one. */
const useMapPart = <T,>(store: MapStore | undefined, part: (state: MapState) => T) =>
  useSyncExternalStore(store?.subscribe ?? never, () => (store ? part(store.getSnapshot()) : null));

/** What is picked on the map in `store`, or the map itself. Null while you look at no map. */
export function useMapPick(source: Source, store: MapStore | undefined): MapPick | null {
  const { client, projectId, headRev, schemas } = source;
  const mapId = useMapPart(store, (state) => state.mapId);
  const key = useMapPart(store, (state) => state.pick?.key ?? null);
  const [read, setRead] = useState<Read | null>(null);
  useEffect(() => {
    if (mapId === null) return;
    let isLatest = true;
    const keep = (look: MapLook | null) => isLatest && setRead({ mapId, rev: headRev, look });
    readLook(client, projectId, mapId, headRev).then(keep, () => keep(null));
    return () => {
      isLatest = false;
    };
  }, [client, projectId, mapId, headRev]);

  const subject = `${mapId} ${key}`;
  /** With nobody picked it is any map, as the agent can open another. */
  const toLeave = key === null ? "map" : subject;
  const [leftOut, setLeftOut] = useState<string | null>(null);
  const isLeftOut = leftOut === toLeave;
  // Not while the map is closed, as nothing else is picked then.
  if (store && leftOut !== null && !isLeftOut) setLeftOut(null);
  const leaveOut = useCallback(() => setLeftOut(toLeave), [toLeave]);
  /** Who was missing from a newer version than was read here. */
  const [gone, setGone] = useState<{ readonly read: Read; readonly subject: string } | null>(null);
  if (!store) return null;

  const now = read?.mapId === mapId ? read : null;
  const isGone = now !== null && gone?.read === now && gone.subject === subject;
  const found = now?.look && !isGone && !isLeftOut ? find(now.look, key, schemas) : null;
  // An older version can't tell that someone isn't there.
  const isMissing = !found && key !== null && !isLeftOut && now?.rev === headRev;
  const why = now?.look ? "is gone" : "can't be read";
  return {
    subject: isLeftOut ? null : subject,
    attachment: found,
    problem: isMissing ? `Your pick ${why}, so it isn't sent` : null,
    leaveOut,
    check: async () => {
      if (!found || !now) throw new Error("Nothing is picked");
      const [words] = wordsOf(found);
      const name = found.kind === "place" ? `What's at ${words}` : words;
      const look = await inTime(readLatest(source, now.mapId)).catch((err) => {
        const reason = parseErrorPayload(err).message.replace(/[.\s]+$/, "");
        const why = `${name} couldn't be checked: ${reason}.`;
        throw notSent(why, "Send it again, or press × to leave this out.");
      });
      const latest = find(look, key, schemas);
      if (!latest) {
        setGone({ read: now, subject });
        throw notSent(
          `${name} isn't on the map any more.`,
          "Send it again to go without your pick.",
        );
      }
      if (`${wordsOf(latest)}` !== `${wordsOf(found)}`)
        throw notSent(`${name} has changed.`, "Check what goes with it, then send it again.");
      return latest;
    },
  };
}

export interface MapChipProps {
  readonly pick: MapPick;
  readonly onLeaveOut: () => void;
}

/** What goes with your message from the map. Its row stays, so the message box never jumps. */
export function MapChip({ pick, onLeaveOut }: MapChipProps) {
  const { attachment, problem } = pick;
  const [name, map] = attachment ? wordsOf(attachment) : [];
  return (
    <section className="crt-chat-picked" aria-label="Picked on the map">
      <output className="crt-sr-only">{problem}</output>
      {(attachment || problem) && (
        <div className="crt-attachment crt-arrive" data-problem={problem !== null}>
          {problem ? <span aria-hidden="true">!</span> : <Icon name="map" size={12} />}
          <span className="crt-chat-picked-words" aria-hidden={problem !== null}>
            {problem ?? <bdi>{name}</bdi>}
            {map && (
              <>
                {" · "}
                <bdi>{map}</bdi>
              </>
            )}
          </span>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={`Leave out ${name ?? "your pick"}`}
            onClick={() => {
              pick.leaveOut();
              onLeaveOut();
            }}
          >
            ×
          </Button>
        </div>
      )}
    </section>
  );
}
