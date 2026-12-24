import { useEffect, useState } from "react";
import { parseRomRegion } from "../hex/hexModel";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { BytePlace } from "./bytePlaces";

/** Bytes by where they start. Missing until they have been read, and null when they can't be. */
type Answers = ReadonlyMap<number, readonly number[] | null>;

export interface BytesAt {
  readonly bytes: Answers;
  /** Why the last failed read failed. */
  readonly failed: string | null;
  /** Reads again what couldn't be read. */
  readonly retry: () => void;
}

interface Held {
  readonly wanted: string;
  readonly bytes: Answers;
  readonly failed: string | null;
}

/** The most the runtime reads at once. */
const MAX_READ = 4096;

/** Every read loads the whole game, so places near each other share one. */
function nextRead(places: readonly BytePlace[]): readonly BytePlace[] {
  const start = places[0]?.offset ?? 0;
  return places.filter(({ offset, length }) => offset + length - start <= MAX_READ);
}

async function readPlaces(
  client: StudioClient,
  projectId: string,
  rev: number,
  places: readonly BytePlace[],
): Promise<Answers> {
  const start = places[0]?.offset ?? 0;
  const len = Math.max(...places.map(({ offset, length }) => offset + length - start));
  const params = { project_id: projectId, rev, offset: start, len };
  const parsed = parseRomRegion(await client.invokeCommand("rom_read_region", params));
  if (
    !parsed.ok ||
    parsed.value.rev !== rev ||
    parsed.value.offset !== start ||
    parsed.value.bytes.length !== len
  )
    throw { code: "INVALID_RESPONSE", message: "The answer was for other bytes." };
  const { bytes } = parsed.value;
  return new Map(
    places.map(({ offset, length }) => [
      offset,
      bytes.slice(offset - start, offset - start + length),
    ]),
  );
}

/** For a person: the runtime's own text for these is for a log. */
function whyNotRead(error: unknown): string {
  const { code, message } = parseErrorPayload(error);
  if (code === "INTERNAL") return "The saved game file couldn't be opened.";
  if (code === "NOT_FOUND") return "This version's game file is missing.";
  return message;
}

/**
 * Bytes as they are in one version, read one after another while `reading`, so a save never waits
 * behind them all. `places` go lowest first, each with its own offset.
 */
export function useBytesAt(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  places: readonly BytePlace[],
  reading: boolean,
): BytesAt {
  const wanted = JSON.stringify([projectId, rev, places]);
  const nothing: Held = { wanted, bytes: new Map(), failed: null };
  const [last, setHeld] = useState(nothing);
  const held = last.wanted === wanted ? last : nothing;
  const next = JSON.stringify(nextRead(places.filter(({ offset }) => !held.bytes.has(offset))));

  useEffect(() => {
    // Read back from the text, so equal places in a new array aren't read again.
    const [project, version] = JSON.parse(wanted) as [string, number];
    const asked = JSON.parse(next) as readonly BytePlace[];
    if (!client || !reading || asked.length === 0) return;
    let active = true;
    const add = (answers: Answers, why: string | null) => {
      if (!active) return;
      setHeld((prev) => {
        const kept = prev.wanted === wanted ? prev : { bytes: [], failed: null };
        const bytes = new Map([...kept.bytes, ...answers]);
        return { wanted, bytes, failed: why ?? kept.failed };
      });
    };
    readPlaces(client, project, version, asked).then(
      (answers) => add(answers, null),
      (error) => add(new Map(asked.map(({ offset }) => [offset, null])), whyNotRead(error)),
    );
    return () => {
      active = false;
    };
  }, [client, wanted, next, reading]);

  const retry = () =>
    setHeld(({ wanted, bytes }) => ({
      wanted,
      bytes: new Map([...bytes].filter(([, read]) => read !== null)),
      failed: null,
    }));
  return { bytes: held.bytes, failed: held.failed, retry };
}
