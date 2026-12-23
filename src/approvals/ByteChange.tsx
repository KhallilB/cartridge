import { Button } from "@kb.ui/react";
import { Fragment, useId, useMemo, useState } from "react";
import { ReadFailure } from "../hex/ReadFailure";
import { formatOffset } from "../hex/hexModel";
import { formatBytes } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { useSettled } from "../outcome/useSettled";
import { type ShownPlace, bytesIn, firstBytes, isOutside, placesIn } from "./bytePlaces";
import { type BytePatch, count } from "./model";
import { useBytesAt } from "./useBytesAt";
import "../outcome/result.css";
import "./byteChange.css";

/** Across the whole suggestion. The rest is counted in words. */
const SHOWN_BYTES = 64;
/** More places than this start folded, so scattered changes stay short. */
const SHOWN_AT_FIRST = 8;
/** Fits twice, side by side, in a card 280px wide. */
const ROW_BYTES = 4;

type Bytes = readonly number[];
/** By where each place starts. Missing until read, and null when it can't be. */
type Before = ReadonlyMap<number, Bytes | null>;

interface SideProps {
  readonly caption: string;
  /** Null while they are being read. */
  readonly bytes: readonly number[] | null;
  readonly length: number;
  /** What was there before, to mark what differs. */
  readonly was?: readonly number[];
}

function Side({ caption, bytes, length, was }: SideProps) {
  const rows = Array.from({ length: Math.ceil(length / ROW_BYTES) }, (_, row) => row * ROW_BYTES);
  return (
    <figure
      className="crt-result-side"
      aria-label={caption}
      aria-busy={bytes === null || undefined}
    >
      <figcaption>{caption}</figcaption>
      <div className="crt-voice-counts">
        {rows.map((start) => (
          <div key={start} className="crt-byte-row">
            {bytes?.slice(start, start + ROW_BYTES).map((byte, i) => {
              const at = start + i;
              const text = formatBytes([byte]);
              return (
                <Fragment key={at}>
                  {i > 0 && " "}
                  {was && was[at] !== byte ? <mark>{text}</mark> : text}
                </Fragment>
              );
            })}
          </div>
        ))}
      </div>
    </figure>
  );
}

/** Which bytes change, from what to what, with neighbours together. */
function changesInWords(was: Bytes, after: Bytes): string {
  const runs: { start: number; end: number }[] = [];
  after.forEach((byte, at) => {
    if (was[at] === byte) return;
    const last = runs.at(-1);
    if (last?.end === at) last.end = at + 1;
    else runs.push({ start: at, end: at + 1 });
  });
  const words = runs.map(({ start, end }) => {
    const which = end - start === 1 ? `byte ${end}` : `bytes ${start + 1} through ${end}`;
    const [from, to] = [was, after].map((bytes) => formatBytes(bytes.slice(start, end)));
    return `${which} from ${from} to ${to}`;
  });
  return words.join(", ") || "nothing changes";
}

function whereIs(place: ShownPlace, romSize: number | undefined): string {
  const size = count(place.length, "byte");
  if (isOutside(place, romSize)) return `${size}, outside the game`;
  return place.offset === 0
    ? `${size} at the start of the game`
    : `${size}, starting ${count(place.offset, "byte")} into the game`;
}

const inPlaces = (bytes: number, places: number) =>
  `${count(bytes, "byte")} in ${count(places, "place")}`;

/** How many bytes really change in each place, for the places that change at all. */
function changesIn(shown: readonly ShownPlace[], before: Before) {
  const changes = shown.map(({ offset, after }) => {
    const was = before.get(offset);
    return after.filter((byte, at) => was?.[at] !== byte).length;
  });
  return changes.filter((bytes) => bytes > 0);
}

interface PlaceProps {
  readonly place: ShownPlace;
  readonly where: string;
  /** What the first side is called, or null when there is only After. */
  readonly caption: string | null;
  readonly was: Bytes | undefined;
  readonly onOpen?: () => void;
}

function Place({ place: { offset, after }, where, caption, was, onOpen }: PlaceProps) {
  const id = useId();
  const address = formatOffset(offset);
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset would announce a form.
    <div role="group" aria-labelledby={id}>
      <p className="crt-byte-place">
        <span id={id}>{where}</span>{" "}
        {onOpen ? (
          <button
            type="button"
            className="crt-byte-address crt-voice-counts"
            aria-label={`View bytes at ${address}`}
            onClick={onOpen}
          >
            {address}
          </button>
        ) : (
          <span className="crt-byte-address crt-voice-counts">{address}</span>
        )}
      </p>
      <div className="crt-result" data-split={caption !== null || undefined}>
        {caption !== null && (
          <>
            <Side caption={caption} bytes={was ?? null} length={after.length} />
            <span className="crt-result-arrow" aria-hidden="true">
              →
            </span>
          </>
        )}
        <Side caption="After" bytes={after} length={after.length} was={was} />
      </div>
    </div>
  );
}

interface SpokenChangesProps {
  readonly places: readonly ShownPlace[];
  readonly before: Before;
  readonly romSize: number | undefined;
  readonly saved: boolean;
}

/** For screen readers, which rarely say that a byte is marked. Only a new change is announced. */
function SpokenChanges({ places, before, romSize, saved }: SpokenChangesProps) {
  const waiting = places.some((at) => !isOutside(at, romSize) && !before.has(at.offset));
  const sentences = places.flatMap((place) => {
    const was = before.get(place.offset);
    return was ? `${whereIs(place, romSize)}: ${changesInWords(was, place.after)}.` : [];
  });
  const words = sentences.join(" ");
  const announced = useSettled(waiting || saved ? null : words);
  if (saved) return <p className="crt-sr-only">{words}</p>;
  return <output className="crt-sr-only">{announced}</output>;
}

export interface ByteChangeProps {
  readonly client: StudioClient | undefined;
  readonly projectId: string;
  /** The version it was made for. */
  readonly rev: number;
  readonly patches: readonly BytePatch[];
  readonly romSize: number | undefined;
  readonly saved: boolean;
  /** False once the game has moved on, when only After still says something. */
  readonly compare: boolean;
  readonly onOpenBytes?: (offset: number) => void;
}

/** The bytes a suggestion writes, beside what is there in the version it was made for. */
export function ByteChange(p: ByteChangeProps) {
  const { client, projectId, rev, patches, romSize, saved, onOpenBytes } = p;
  const compare = p.compare && client !== undefined;
  // The game may have shrunk since a saved suggestion fitted in it.
  const madeForSize = saved ? undefined : romSize;
  const [showAll, setShowAll] = useState(false);
  const { places, shown, first, rest } = useMemo(() => {
    const shown = firstBytes(patches, SHOWN_BYTES);
    const toRead = (some: readonly ShownPlace[]) =>
      some
        .filter((place) => !isOutside(place, madeForSize))
        .map(({ offset, after }) => ({ offset, length: after.length }));
    return {
      places: placesIn(patches),
      shown,
      first: toRead(shown.slice(0, SHOWN_AT_FIRST)),
      rest: toRead(shown.slice(SHOWN_AT_FIRST)),
    };
  }, [patches, madeForSize]);
  const start = useBytesAt(client, projectId, rev, first, compare);
  const more = useBytesAt(client, projectId, rev, rest, compare && showAll);
  const before = new Map(compare ? [...start.bytes, ...more.bytes] : []);
  const failed = compare ? (start.failed ?? (showAll ? more.failed : null)) : null;

  const caption = saved ? "Before" : "Now";
  const folds = shown.length > SHOWN_AT_FIRST;
  const visible = showAll ? shown : shown.slice(0, SHOWN_AT_FIRST);
  const hasSides = (place: ShownPlace) =>
    compare && !isOutside(place, madeForSize) && before.get(place.offset) !== null;

  const total = bytesIn(places);
  const unseen = total - shown.reduce((sum, { after }) => sum + after.length, 0);
  // Until every byte has been compared, only what it sets is certain.
  const compared = unseen === 0 && shown.every(({ offset }) => before.get(offset));
  const changes = changesIn(shown, before);
  const changedBytes = changes.reduce((sum, bytes) => sum + bytes, 0);
  const summary = !compared
    ? `Sets ${inPlaces(total, places.length)}`
    : changedBytes === 0
      ? "Changes nothing"
      : `Changes ${inPlaces(changedBytes, changes.length)}`;

  const spoken = { before, romSize: madeForSize, saved };
  const morePlaces = places.length - shown.length;
  const folded = shown.length - SHOWN_AT_FIRST;
  const hidden = count(folded + morePlaces, "more place");
  return (
    <div className="crt-byte-change" data-state={saved ? "committed" : "proposed"}>
      <p className="crt-proposal-summary">{summary}</p>
      {visible.map((place) => (
        <Place
          key={place.offset}
          place={place}
          where={whereIs(place, madeForSize)}
          caption={hasSides(place) ? caption : null}
          was={before.get(place.offset) ?? undefined}
          onOpen={
            onOpenBytes && !isOutside(place, romSize) ? () => onOpenBytes(place.offset) : undefined
          }
        />
      ))}
      {failed !== null && (
        <ReadFailure
          title={`${caption} can't be read.`}
          message={failed}
          onRetry={() => {
            start.retry();
            more.retry();
          }}
        />
      )}
      {folds && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-expanded={showAll}
          onClick={() => setShowAll(!showAll)}
        >
          {showAll ? "Show fewer places" : `Show ${morePlaces > 0 ? `${folded} of ` : ""}${hidden}`}
        </Button>
      )}
      {unseen > 0 && (showAll || !folds) && (
        <p className="crt-proposal-summary">
          {`${count(unseen, "more byte")}${morePlaces > 0 ? `, including ${count(morePlaces, "more place")}` : ""}`}
        </p>
      )}
      {/* Apart, so opening the rest doesn't say the first ones again. */}
      <SpokenChanges {...spoken} places={shown.slice(0, SHOWN_AT_FIRST)} />
      {folds && showAll && <SpokenChanges {...spoken} places={shown.slice(SHOWN_AT_FIRST)} />}
    </div>
  );
}
